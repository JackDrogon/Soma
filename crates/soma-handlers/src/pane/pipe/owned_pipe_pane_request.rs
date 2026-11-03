use std::io;
use std::os::fd::{AsFd, OwnedFd};

use nix::sys::signal::{SigSet, SigmaskHow};
use soma_child::pipe_spawn::{PipeSpawnData, fork_pipe};
use soma_child::prepared_argv::PreparedArgv;
use soma_child::prepared_exec::{ChildExec, PreparedExec};
use soma_child::process_environment::ProcessEnvironment;
#[cfg(feature = "usdt-probes")]
use soma_child::spawn_probe;
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::executor::CmdResult;
use soma_command::queue::queues::CommandQueues;
use soma_error::error::{Error, ProcessError, Result};
use soma_id::model_key::PaneKey;
use soma_id::queue_item::QueueFlow;
use soma_mux::window::pipe_command_request::PipeCommandRequest;
use soma_platform::defaults::PATH_BSHELL;
use soma_resource::io::DescriptorClass;
use soma_resource::kind::Fd;
use soma_server::server_io::ServerIo;
#[cfg(feature = "usdt-probes")]
use soma_usdt::trace;

/// Commits a request after any previous stream is closed: validates the pane, prepares fork/exec,
/// restores the parent signal mask, and installs the new pipe handle. Reports missing targets,
/// socketpair or fork failures to the retained queue item; close-only requests need no process.
pub(super) fn run_pipe_pane_request(command: CommandBorrow<'_>, request: &PipeCommandRequest) -> CmdResult {
    // Step 1: validate the retained target before close-only completion or allocating pipe resources.
    let mux = command.mux();
    let exists = mux.with_registry(|registry| {
        registry
            .pane(request.pane())
            .is_some()
    });
    if !exists {
        let error = Error::from(ProcessError::PipePaneTargetGone);
        CommandQueues::new(command)
            .item(request.item())
            .report(&error);
        return Err(error);
    }
    let Some(pipe_command) = request.command() else {
        return Ok(QueueFlow::Normal);
    };

    // Step 2: fork with owned exec inputs and restore the parent's mask before publishing its stream.
    let descriptor = {
        let (parent, child) = open_pipe_socket(command, request)?;
        let prepared_argv = PreparedArgv::from_words(&[b"sh", b"-c", pipe_command]);
        let argv_view = prepared_argv.child_view();
        let environment = ProcessEnvironment::capture();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(PATH_BSHELL.as_bytes(), environment_view);
        let prepared_exec =
            PreparedExec::prepare(argv_view, environment_view, &prepared_path, PATH_BSHELL.as_bytes());
        let oldset = SigSet::all()
            .thread_swap_mask(SigmaskHow::SIG_BLOCK)
            .unwrap_or_else(|error| soma_log::fatal!(error, "sigprocmask"));
        let spawn_data = PipeSpawnData::prepare(
            ChildExec::borrowed(&prepared_exec),
            oldset,
            [parent.as_fd(), child.as_fd()],
            request.pipe_to_stdin(),
            request.pipe_from_stdout(),
        );
        let fork_result = fork_pipe(&spawn_data);
        record_pipe_fork(command, request, fork_result, &oldset)?;
        drop(child);
        parent
    };

    // Step 3: install the parent stream only after fork bookkeeping and child-FD release.
    // `-O` writes pane output to the pipe; `-I` reads the pipe into the pane.
    let io = mux
        .streams()
        .io();
    let handle = match io.open_descriptor::<Fd>(descriptor, DescriptorClass::Pipe) {
        Ok(handle) => handle,
        Err(error) => {
            soma_log::log_debug!("pipe-pane stream open failed: {}", error);
            return Ok(QueueFlow::Normal);
        }
    };

    mux.with_pane_process_mut(request.pane(), |record| {
        record
            .io_mut()
            .start_pipe(handle, request.pipe_from_stdout(), request.pipe_to_stdin());
    })
    .expect("pipe pane process disappeared");

    Ok(QueueFlow::Normal)
}

/// Opens the socketpair section of `cmd_pipe_pane_exec()` after target validation.
/// Both owned descriptors remain with the caller across fork and parent mask restoration.
/// # Panics
/// Probe-enabled builds require socketpair errors to carry an OS errno.
/// # Errors
/// Reports and returns socketpair failure to the retained queue item.
fn open_pipe_socket(command: CommandBorrow<'_>, request: &PipeCommandRequest) -> Result<(OwnedFd, OwnedFd)> {
    use std::os::unix::net::UnixStream;

    #[cfg(feature = "usdt-probes")]
    trace::spawn_start(|| spawn_probe::PIPE_PANE);
    match UnixStream::pair() {
        Ok((parent, child)) => Ok((parent.into(), child.into())),
        Err(error) => {
            #[cfg(feature = "usdt-probes")]
            trace::spawn_parent(|| {
                (
                    spawn_probe::PIPE_PANE,
                    -1,
                    error
                        .raw_os_error()
                        .expect("socketpair OS error"),
                )
            });
            let error = Error::from(ProcessError::PipePaneSocketPair {
                source: error,
            });
            CommandQueues::new(command)
                .item(request.item())
                .report(&error);
            Err(error)
        }
    }
}

/// Records the parent fork result from `cmd_pipe_pane_exec()` while all exec inputs and FDs stay live.
/// Restores the signal mask before reporting failure or allowing the caller to close the child FD.
/// # Panics
/// Panics if the retained pane's process record is absent or a probe error lacks OS errno.
/// # Errors
/// Reports and returns fork failure after clearing the pane's pipe PID.
fn record_pipe_fork(
    command: CommandBorrow<'_>,
    request: &PipeCommandRequest,
    fork_result: io::Result<u32>,
    oldset: &SigSet,
) -> Result<()> {
    let mux = command.mux();
    match fork_result {
        Err(error) => {
            mux.with_pane_process_mut(request.pane(), |record| {
                record
                    .process_mut()
                    .set_pipe_pid(None)
            })
            .expect("pipe pane process disappeared");
            #[cfg(feature = "usdt-probes")]
            trace::spawn_parent(|| {
                (
                    spawn_probe::PIPE_PANE,
                    -1,
                    error
                        .raw_os_error()
                        .expect("pipe fork OS error"),
                )
            });
            let _ = oldset.thread_set_mask();
            let error = Error::from(ProcessError::PipePaneFork {
                source: error,
            });
            CommandQueues::new(command)
                .item(request.item())
                .report(&error);
            Err(error)
        }
        Ok(pipe_pid) => {
            mux.with_pane_process_mut(request.pane(), |record| {
                record
                    .process_mut()
                    .set_pipe_pid(Some(pipe_pid))
            })
            .expect("pipe pane process disappeared");
            #[cfg(feature = "usdt-probes")]
            trace::spawn_parent(|| (spawn_probe::PIPE_PANE, pipe_pid.cast_signed(), 0));
            let _ = oldset.thread_set_mask();
            Ok(())
        }
    }
}

/// Runs a replacement only for its original pane, then delivers its result before draining the queue.
/// Mismatched targets are reported as lost; removed command receivers ignore delivery.
pub(crate) fn commit_pipe_pane_request(
    command: CommandBorrow<'_>,
    request: PipeCommandRequest,
    pane: PaneKey,
    io: &mut ServerIo<'_>,
) -> bool {
    let item = request.item();
    let retval = if pane == request.pane() {
        run_pipe_pane_request(command, &request)
    } else {
        let error = Error::from(ProcessError::PipePaneTargetGone);
        CommandQueues::new(command)
            .item(item)
            .report(&error);
        Err(error)
    };
    complete_pipe_pane_request(command, request, retval, io)
}

/// Drops the request before sending its result and draining the woken command's queue.
pub(crate) fn complete_pipe_pane_request(
    command: CommandBorrow<'_>,
    mut request: PipeCommandRequest,
    retval: CmdResult,
    io: &mut ServerIo<'_>,
) -> bool {
    let item = request.item();
    let completion = request.take_completion();
    drop(request);
    if let Some(completion) = completion {
        completion.complete(retval);
    }

    CommandQueues::new(command).continue_woken(item, io)
}

/// Reports a lost pipe target and delivers failure before draining its command.
pub(crate) fn cancel_pipe_pane_request(
    command: CommandBorrow<'_>,
    request: PipeCommandRequest,
    io: &mut ServerIo<'_>,
) -> bool {
    let error = Error::from(ProcessError::PipePaneTargetGone);
    CommandQueues::new(command)
        .item(request.item())
        .report(&error);
    complete_pipe_pane_request(command, request, Err(error), io)
}

#[cfg(test)]
pub(crate) mod tests {
    use soma_test_harness::local_runtime;

    use super::*;
    use crate::pane::pipe::pipe;

    pub(crate) mod replacement_order {
        use std::cell::RefCell;
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        use soma_cell::geometry::Size;
        use soma_command::queue::cmd_ctx::CmdCtx;
        use soma_command::queue::executor::Executor;
        use soma_command::queue::queues::cmdq_next;
        use soma_language::command::Command;
        use soma_language::command_id::CommandId;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::QueueState;

        use super::*;
        use crate::table::registration;
        use crate::test_fixtures::{CommandFixture, finish_loading, mock, queue_trace, record_trace};

        static EXECUTOR: Executor = Executor::new(
            |id, command, context| match id {
                CommandId::WaitFor => observe_pipe_tail(command, context),
                _ => mock::handler(id, command, context),
            },
            mock::continuation,
            mock::prompt_input,
        )
        .with_async(|id| match id {
            CommandId::WaitFor => None,
            _ => registration::async_command(id),
        });

        fn observe_pipe_tail(command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
            let pane = context
                .state()
                .current_target()
                .pane
                .unwrap();
            context
                .command_borrow()
                .mux()
                .with_pane_process(pane, |record| {
                    let io = record.io();
                    assert!(
                        io.pipe()
                            .is_none()
                    );
                    assert!(io.has_live_pty());
                });
            let io = context.io();
            assert!(io.with_jobs(|jobs| jobs.is_empty()));
            let label = command
                .args()
                .string(0)
                .unwrap();
            let label: &[u8] = label.as_ref();
            if label == b"queue continuation(old pipe EOF, PTY open, original socketpair error)" {
                let ui = context
                    .command_borrow()
                    .ui();
                let messages = ui
                    .message_log()
                    .newest_first();
                // The observing command adds a diagnostic, but not a replacement error.
                assert!(
                    messages[0]
                        .text
                        .starts_with(b"command: wait-for ")
                );
                assert_eq!(
                    messages[1]
                        .text
                        .as_slice(),
                    b"message: socketpair error: Too many open files"
                );
            }
            use std::str;
            record_trace(context.state(), str::from_utf8(label).unwrap());
            Ok(QueueFlow::Normal)
        }

        /// Given an exited pane, when close-only or formatted pipe arguments are supplied, then exit errors win without effects.
        #[test]
        fn exited_pane_errors_before_close_only_or_format_argument_effects() {
            use soma_command::parser;
            use soma_server::{pane_create, pane_selection, session_links};

            use crate::test_fixtures;

            local_runtime::run_local(|| async {
                // Given
                let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let window = test_fixtures::window(
                    core.server_borrow(),
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                // Without a client, target lookup falls back to the best session, which needs an active pane.
                assert!(pane_selection::set_active_pane(core.server_borrow(), window, pane, false));
                let session = test_fixtures::indexed_session(mux, b"pipe-exited", 0, 0);
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                session_links::set_current(core.server_borrow(), session, Some(link));
                let id = mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let process = processes
                        .processes_mut()
                        .get_mut(pane)
                        .unwrap();
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    process.record_exit_status(0);
                    pane.mark_exit_status_ready();
                    pane.id()
                });
                let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));

                // When / Then
                for (argument, label) in [
                    ("", "exited(close-only error)"),
                    (" ''", "exited(empty-command error)"),
                    (" '#(printf must-not-start)'", "exited(format not expanded)"),
                ] {
                    let command = format!("pipe-pane -t %{id}{argument}", id = id.get());
                    let list = parser::entry::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                    core.client_borrow()
                        .admission()
                        .append(None, cmdq_get_command(list, None));
                    cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                    let messages = core
                        .ui_borrow()
                        .message_log()
                        .newest_first();
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        b"message: target pane has exited"
                    );
                    assert!(!driver.has_pending_format_start());
                    let io = driver.io_context();
                    assert!(io.with_jobs(|jobs| jobs.is_empty()));
                    mux.with_registry_and_pane_process(|registry, processes| {
                        let process = processes
                            .processes()
                            .get(pane)
                            .unwrap();
                        let pane = registry
                            .pane(pane)
                            .unwrap();
                        assert!(
                            processes
                                .get(pane.model_key())
                                .unwrap()
                                .io()
                                .pipe()
                                .is_none()
                        );
                        assert_eq!(process.pipe_pid(), None);
                    });
                    log.borrow_mut()
                        .push(label);
                }
                assert_eq!(
                    *log.borrow(),
                    ["exited(close-only error)", "exited(empty-command error)", "exited(format not expanded)",]
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a pane PTY and pipe, when the command closes only its pipe, then retirement precedes queue continuation without PTY closure.
        #[test]
        fn close_only_command_retires_pipe_before_queue_continuation_and_keeps_pty_open() {
            use soma_command::parser;
            use soma_id::resolved_target::ResolvedTarget;
            use soma_queue::queue_owner::QueueOwner;
            use soma_server::{pane_create, pane_selection, session_links};

            use crate::{pane_lifecycle, test_fixtures};

            local_runtime::run_local(|| async {
                // Given
                let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let window = test_fixtures::window(
                    core.server_borrow(),
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                // Without a client, target lookup falls back to the best session, which needs an active pane.
                assert!(pane_selection::set_active_pane(core.server_borrow(), window, pane, false));
                let session = test_fixtures::indexed_session(mux, b"pipe-close", 0, 0);
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                session_links::set_current(core.server_borrow(), session, Some(link));
                let id = mux.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .id()
                });
                let (pty, mut pty_peer) = UnixStream::pair().unwrap();
                let (pipe, mut pipe_peer) = UnixStream::pair().unwrap();
                pty_peer
                    .set_nonblocking(true)
                    .unwrap();
                pipe_peer
                    .set_nonblocking(true)
                    .unwrap();
                test_fixtures::install_pty(mux, pane, pty.into());
                test_fixtures::install_pipe(mux, pane, pipe.into(), true, true);
                let log = Rc::new(QueueState::default());
                log.set_current(ResolvedTarget {
                    pane: Some(pane),
                    ..ResolvedTarget::EMPTY
                });
                let command = format!("pipe-pane -t %{}", id.get());
                let list = parser::entry::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                let clients = core.client_borrow();
                let _predecessor = clients
                    .admission()
                    .append(None, cmdq_get_command(list, None));
                clients
                    .admission()
                    .append(
                        None,
                        test_fixtures::catalogue_command(
                            core.client_borrow(),
                            &[b"wait-for", b"queue continuation(pipe EOF, PTY open)"],
                            Some(Rc::clone(&log)),
                        ),
                    );

                // When
                cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                assert!(queue_trace(&log).is_empty(), "queue continued before pipe retirement");
                mux.with_pane_process(pane, |record| {
                    let pane = record.io();
                    assert!(pane.has_live_pipe());
                    assert!(pane.has_live_pty());
                });
                record_trace(&log, "close queued(pipe and PTY still open)");
                pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());

                // Then
                assert_eq!(
                    queue_trace(&log),
                    ["close queued(pipe and PTY still open)", "queue continuation(pipe EOF, PTY open)",]
                );
                assert_eq!(
                    pipe_peer
                        .read(&mut [0; 1])
                        .unwrap(),
                    0
                );
                assert_eq!(
                    pty_peer
                        .read(&mut [0; 1])
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::WouldBlock
                );
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Global),
                    None
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given an old pipe and exhausted descriptors, when replacement commits, then old pipe retirement and original error precede continuation.
        #[test]
        fn replacement_socketpair_failure_retires_old_pipe_but_not_pty_before_queue_completion() {
            use std::env;

            use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
            use soma_command::parser;
            use soma_id::resolved_target::ResolvedTarget;
            use soma_queue::queue_owner::QueueOwner;
            use soma_server::{pane_create, pane_selection, session_links};
            use soma_test_harness::child_test;

            use crate::{pane_lifecycle, test_fixtures};

            const CHILD_ENV: &str = "SOMA_PIPE_REPLACE_ERROR_CHILD";
            if env::var_os(CHILD_ENV).is_none() {
                child_test::run_isolated_child(
                    CHILD_ENV,
                    "pane::pipe::owned_pipe_pane_request::tests::replacement_order::replacement_socketpair_failure_retires_old_pipe_but_not_pty_before_queue_completion",
                );
                return;
            }

            local_runtime::run_local(|| async {
                // Given
                let owner = Rc::new(CommandFixture::with_executor(&EXECUTOR));
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let window = test_fixtures::window(
                    core.server_borrow(),
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                // Without a client, target lookup falls back to the best session, which needs an active pane.
                assert!(pane_selection::set_active_pane(core.server_borrow(), window, pane, false));
                let session = test_fixtures::indexed_session(mux, b"pipe-replace", 0, 0);
                let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                session_links::set_current(core.server_borrow(), session, Some(link));
                let id = mux.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .id()
                });
                let (pty, mut pty_peer) = UnixStream::pair().unwrap();
                let (pipe, mut pipe_peer) = UnixStream::pair().unwrap();
                pty_peer
                    .set_nonblocking(true)
                    .unwrap();
                pipe_peer
                    .set_nonblocking(true)
                    .unwrap();
                test_fixtures::install_pty(mux, pane, pty.into());
                test_fixtures::install_pipe(mux, pane, pipe.into(), true, true);
                let log = Rc::new(QueueState::default());
                log.set_current(ResolvedTarget {
                    pane: Some(pane),
                    ..ResolvedTarget::EMPTY
                });
                let command = format!("pipe-pane -t %{} 'printf must-not-fork'", id.get());
                let list = parser::entry::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                let clients = core.client_borrow();
                let _predecessor = clients
                    .admission()
                    .append(None, cmdq_get_command(list, None));
                clients
                    .admission()
                    .append(
                        None,
                        test_fixtures::catalogue_command(
                            core.client_borrow(),
                            &[
                                b"wait-for",
                                b"queue continuation(old pipe EOF, PTY open, original socketpair error)",
                            ],
                            Some(Rc::clone(&log)),
                        ),
                    );

                // When
                cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                assert!(queue_trace(&log).is_empty());
                mux.with_pane_process(pane, |record| {
                    let pane = record.io();
                    assert!(pane.has_live_pipe());
                    assert!(pane.has_live_pty());
                });
                record_trace(&log, "replacement queued(old pipe and PTY still open)");
                let limit = getrlimit(Resource::Nofile);
                setrlimit(
                    Resource::Nofile,
                    Rlimit {
                        current: Some(0),
                        ..limit
                    },
                )
                .unwrap();
                pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
                setrlimit(Resource::Nofile, limit).unwrap();

                // Then
                assert_eq!(
                    queue_trace(&log),
                    [
                        "replacement queued(old pipe and PTY still open)",
                        "queue continuation(old pipe EOF, PTY open, original socketpair error)",
                    ]
                );
                assert_eq!(
                    pipe_peer
                        .read(&mut [0; 1])
                        .unwrap(),
                    0
                );
                assert_eq!(
                    pty_peer
                        .read(&mut [0; 1])
                        .unwrap_err()
                        .kind(),
                    io::ErrorKind::WouldBlock
                );
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Global),
                    None
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a pane cursor and pipe PID, when pipe ownership is installed then tasks start, its snapshot is stable and no Job is registered.
        #[test]
        fn start_pipe_snapshots_offset_before_tasks_start_and_pipe_pid_is_not_a_job() {
            use soma_server::pane_create;

            use crate::test_fixtures;

            local_runtime::run_local(|| async {
                // Given
                let owner = test_fixtures::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = test_fixtures::IoFixture::start(owner).unwrap();
                let window = test_fixtures::window(
                    core.server_borrow(),
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                let pane = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
                let (pipe, _peer) = UnixStream::pair().unwrap();
                let pid = 4242;
                let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));

                // When
                mux.with_pane_process_mut(pane, |record| {
                    record
                        .process_mut()
                        .set_pipe_pid(Some(pid));
                    record
                        .io_mut()
                        .output_offset_mut()
                        .set_used(17);
                });
                let io = driver.io_context();
                assert!(io.with_jobs(|jobs| jobs.is_empty()));
                log.borrow_mut()
                    .push("pipe PID stored(no Job)");
                test_fixtures::install_pipe(mux, pane, pipe.into(), true, true);
                mux.with_pane_process_mut(pane, |record| {
                    let pane = record.io_mut();
                    assert_eq!(
                        pane.pipe_offset()
                            .used(),
                        17
                    );
                    log.borrow_mut()
                        .push("start_pipe(offset snapshotted, tasks not started)");
                    pane.output_offset_mut()
                        .set_used(23);
                    assert!(
                        pane.streams_to_start()
                            .pipe
                            .is_some()
                    );
                    assert_eq!(
                        pane.pipe_offset()
                            .used(),
                        17
                    );
                    assert_eq!(
                        record
                            .process()
                            .pipe_pid(),
                        Some(pid)
                    );
                    log.borrow_mut()
                        .push("tasks selected(snapshot unchanged)");
                });

                // Then
                let io = driver.io_context();
                assert!(io.with_jobs(|jobs| jobs.is_empty()));
                assert!(
                    !mux.streams()
                        .io()
                        .complete_wait(pid, 0),
                    "a pipe PID has no job child wait"
                );
                let io = driver.io_context();
                assert!(io.with_jobs(|jobs| jobs.is_empty()));
                assert_eq!(
                    *log.borrow(),
                    [
                        "pipe PID stored(no Job)",
                        "start_pipe(offset snapshotted, tasks not started)",
                        "tasks selected(snapshot unchanged)",
                    ]
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod completion_order {
        use std::iter;
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        use soma_client::client_flags::ClientFlags;
        use soma_command::parser::entry;
        use soma_command::queue::cmd_ctx::CmdCtx;
        use soma_command::queue::executor::{CmdResult, Executor};
        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::option_owner::OptionOwner;
        use soma_control::control_clients::ControlClients;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_id::queue_item::QueueFlow;
        use soma_language::command::Command;
        use soma_language::command_id::CommandId;
        use soma_mux::deferred_free::DeferredFree;
        use soma_mux::window::pane_close_slots::PaneCloseAction;
        use soma_mux::window::panes::Panes;
        use soma_mux::window::pipe_command_request::PipeCommandRequest;
        use soma_mux::window::windows::Windows;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_owner::QueueOwner;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_server::event_dispatch::{self, SinkExecutor};
        use soma_server::server_borrow::ServerBorrow;
        use soma_server::window_lifecycle;
        use soma_test_harness::local_runtime;

        use crate::pane::pipe::owned_pipe_pane_request;
        use crate::table::registration;
        use crate::test_fixtures;
        use crate::test_fixtures::root::{clients, control, pane};
        use crate::test_fixtures::{CommandFixture, IoFixture, mock, queue_trace, record_trace};

        static EXECUTOR: Executor = Executor::new(
            |id, command, context| match id {
                CommandId::WaitFor => observe_queue_step(command, context),
                _ => mock::command(id, command, context),
            },
            mock::continuation,
            mock::prompt_input,
        )
        .with_async(|id| match id {
            CommandId::WaitFor => None,
            _ => registration::async_command(id),
        });

        static SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe_completion_hook,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        /// A raw reply marks the hook's position without accessing control's private output buffers.
        fn observe_completion_hook(server: ServerBorrow<'_>, notification: &Notification) {
            if notification.name() != b"after-pipe-pane" && notification.name() != b"command-error" {
                event_dispatch::hook_event(server, notification);
                return;
            }
            let clients = server.clients();
            let client = clients.with_clients(|clients| clients.client_keys()[0]);
            let pending = clients
                .queue()
                .with_queue(QueueOwner::Client(client), |queue| queue.current())
                .expect("completion hook has a current item");
            assert_eq!(
                format!("{pending:?}").as_bytes(),
                server
                    .formats()
                    .options(OptionOwner::Global)
                    .string(b"@pipe-pending")
            );
            assert!(
                clients
                    .admission()
                    .is_current(pending)
            );
            clients
                .queue()
                .with_item(pending, |item| {
                    assert!(queue_trace(item.state()).is_empty(), "hook must precede the sibling");
                    record_trace(item.state(), "hook");
                });
            ControlClients::new(server.control())
                .context(client)
                .write_fmt(|line| line.bytes(b"%hook"));
        }

        /// Both successors leave protocol witnesses, so their position is checked against the pipe's guard.
        fn observe_queue_step(command: &Command, context: &mut CmdCtx<'_, '_>) -> CmdResult {
            let label: &[u8] = command
                .args()
                .string(0)
                .unwrap()
                .as_ref();
            let trace = queue_trace(context.state());
            assert_eq!(
                trace
                    .first()
                    .map(String::as_str),
                Some("hook")
            );
            let marker = match label {
                b"sibling" => b"sibling".as_slice(),
                b"tail" => b"%tail".as_slice(),
                _ => panic!("unexpected queue observer: {label:?}"),
            };
            ControlClients::new(
                context
                    .command_borrow()
                    .server()
                    .control(),
            )
            .context(
                context
                    .client_key()
                    .unwrap(),
            )
            .write_fmt(|line| line.bytes(marker));
            mock::command(CommandId::WaitFor, command, context)
        }

        /// Awaited pipe results finish hooks and guards before draining successors in the same call.
        #[test]
        fn pipe_results_finish_hooks_and_guards_before_same_queue_drain() {
            local_runtime::run_local(|| async {
                for outcome in ["close-only", "complete", "cancelled", "mismatched", "missing"] {
                    // Step 1: a real replacement command waits on an existing pipe stream.
                    // The test and I/O fixture share the stores reached by the injected observers.
                    let owner = Rc::new(CommandFixture::with_tables(&EXECUTOR, &SINKS));
                    let core = owner.shared_state();
                    let mut driver = IoFixture::start(owner).unwrap();
                    test_fixtures::finish_loading(core.command_borrow(), &mut driver.io_context());
                    let session = clients::session(&core, b"pipe-completion");
                    let link = test_fixtures::link_window(core.server_borrow(), session, 0, b"pipe");
                    let mux = core.mux_borrow();
                    let (target, other, id) = mux.with_registry(|registry| {
                        let window = registry
                            .winlink(link)
                            .unwrap()
                            .window_key()
                            .unwrap();
                        let panes = registry
                            .window(window)
                            .unwrap()
                            .panes();
                        (
                            panes[0],
                            panes[1],
                            registry
                                .pane(panes[0])
                                .unwrap()
                                .id(),
                        )
                    });
                    let (pty, _pty_peer) = UnixStream::pair().unwrap();
                    let (pipe, _pipe_peer) = UnixStream::pair().unwrap();
                    test_fixtures::install_pty(mux, target, pty.into());
                    test_fixtures::install_pipe(mux, target, pipe.into(), true, true);
                    let client = control::queued_client(&core);
                    let clients = core.client_borrow();
                    clients.with_registry_and_clients_mut(|models, clients| {
                        let client = clients
                            .client_mut(client)
                            .unwrap();
                        client.set_session(models.session(session));
                        client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    });
                    let line = format!("pipe-pane -t %{} 'cat'; wait-for sibling", id.get());
                    let list = entry::parse(core.command_borrow(), line.as_bytes(), None).unwrap();
                    // The pipe, sibling and independent tail share only their observation log.
                    let log = Rc::new(QueueState::new(None, None, QueueStateFlags::CONTROL));
                    clients
                        .admission()
                        .append(Some(client), cmdq_get_command(list, Some(Rc::clone(&log))));
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                    let pending = clients
                        .queue()
                        .with_queue(QueueOwner::Client(client), |queue| queue.current())
                        .unwrap();
                    assert!(queue_trace(&log).is_empty(), "{outcome}");

                    // Step 2: take the request through the same synchronous close pass as pane lifecycle dispatch.
                    let completion = Panes::new(mux)
                        .step_pane_lifecycle(target)
                        .expect("existing pipe closes before its replacement is committed");
                    let PaneCloseAction::PipeCommand(mut queued) = completion.action else {
                        panic!("pipe-pane must queue a pipe command");
                    };
                    assert_eq!(queued.item(), pending);
                    assert_eq!(
                        queued
                            .command()
                            .map(|command| command.as_slice()),
                        Some(b"cat".as_slice())
                    );
                    let completion = queued
                        .take_completion()
                        .expect("queued command has a result sender");
                    drop(queued);
                    assert!(!Panes::new(mux).advance_completed_lifecycle(target, false, false));
                    mux.globals()
                        .global_options()
                        .borrow_mut()
                        .set_string(b"@pipe-pending", format!("{pending:?}").as_bytes(), false);
                    let fails = !matches!(outcome, "close-only" | "complete");
                    let hook = if fails {
                        b"command-error".as_slice()
                    } else {
                        b"after-pipe-pane".as_slice()
                    };
                    let events = Events::new(
                        core.events_borrow()
                            .dispatch(),
                    );
                    let sink = events.add_sink(hook, SinkKind::HookEvent);
                    clients
                        .admission()
                        .append(
                            Some(client),
                            test_fixtures::catalogue_command(
                                clients,
                                &[b"wait-for", b"tail"],
                                Some(Rc::clone(&log)),
                            ),
                        );
                    let target = if outcome == "missing" {
                        let previous_releases = core.deferred_free_turn_cutoff(usize::MAX);
                        let missing = pane(&core, Default::default());
                        let window = mux.with_registry(|registry| {
                            registry
                                .pane(missing)
                                .unwrap()
                                .window_key()
                                .unwrap()
                        });
                        Windows::new(mux).remove_pane_order(window, missing);
                        let panes = Panes::new(mux);
                        panes.detach_destroyed_pane(missing);
                        panes.finish_pane_destroy(missing);
                        let mut cutoff = core.deferred_free_turn_cutoff(usize::MAX);
                        let releases: Vec<_> = iter::from_fn(|| core.pop_deferred_free(&mut cutoff))
                            .skip(previous_releases)
                            .collect();
                        assert_eq!(releases, [DeferredFree::Pane(missing)]);
                        window_lifecycle::reclaim_pane(core.server_borrow(), missing);
                        assert!(mux.with_registry(|registry| {
                            registry
                                .pane(missing)
                                .is_none()
                        }));
                        missing
                    } else {
                        target
                    };
                    let pipe_to_stdin = false;
                    let pipe_from_stdout = false;
                    let request = PipeCommandRequest::new(
                        pending,
                        target,
                        None,
                        pipe_to_stdin,
                        pipe_from_stdout,
                        completion,
                    );

                    // Step 3: all completion paths must finish the hook, guard and queue before returning.
                    let command = core.command_borrow();
                    let mut io = driver.io_context();
                    let completed = match outcome {
                        "close-only" | "missing" => {
                            owned_pipe_pane_request::commit_pipe_pane_request(command, request, target, &mut io)
                        }
                        "complete" => owned_pipe_pane_request::complete_pipe_pane_request(
                            command,
                            request,
                            Ok(QueueFlow::Normal),
                            &mut io,
                        ),
                        "cancelled" => {
                            owned_pipe_pane_request::cancel_pipe_pane_request(command, request, &mut io)
                        }
                        "mismatched" => {
                            owned_pipe_pane_request::commit_pipe_pane_request(command, request, other, &mut io)
                        }
                        _ => unreachable!(),
                    };
                    assert!(completed, "{outcome}");
                    let expected = if fails {
                        vec!["hook", "tail"]
                    } else {
                        vec!["hook", "sibling", "tail"]
                    };
                    assert_eq!(queue_trace(&log), expected, "completion must drain before returning: {outcome}");
                    let lines = control::replies(&core, client);
                    let identity = lines[0]
                        .strip_prefix(b"%begin ")
                        .unwrap();
                    let hook_index = if fails { 2 } else { 1 };
                    assert_eq!(lines[hook_index], b"%hook", "{outcome}");
                    let closing = if fails {
                        b"%error ".as_slice()
                    } else {
                        b"%end ".as_slice()
                    };
                    assert_eq!(lines[hook_index + 1], [closing, identity].concat(), "{outcome}");
                    if fails {
                        assert_eq!(lines[1], b"pipe-pane failed: target no longer exists".as_slice());
                    }
                    assert_eq!(
                        lines
                            .iter()
                            .filter(|line| line.as_slice() == b"sibling")
                            .count(),
                        usize::from(!fails)
                    );
                    assert_eq!(lines[lines.len() - 2], b"%tail", "tail must follow the pipe guard: {outcome}");
                    assert_eq!(cmdq_next(command, Some(client), &mut io), 0, "{outcome}");
                    assert_eq!(queue_trace(&log), expected, "{outcome}");
                    assert_eq!(control::replies(&core, client), lines, "{outcome}");
                    events.remove_sink(sink);
                    driver
                        .shutdown()
                        .await
                        .unwrap();
                }
            })
            .unwrap();
        }
    }

    mod pipe_input {
        use std::future::{self, Future};
        use std::io::Write;
        use std::os::unix::net;
        use std::pin::pin;
        use std::time::Duration;

        use soma_cell::geometry::Size;
        use soma_resource::port::Read;
        use soma_server::pane_create;
        use soma_test_harness::local_runtime as time;

        use super::*;
        use crate::test_fixtures as command_test_support;

        /// A retained pane with a pending PTY and a pipe that has read its input from a live peer.
        async fn registered_pipe_pane(
            core: &command_test_support::CommandFixture,
            input: &[u8],
        ) -> (PaneKey, [net::UnixStream; 2]) {
            use std::os::unix::net::UnixStream;

            let window = command_test_support::window(
                core.server_borrow(),
                Size {
                    width: 80,
                    height: 24,
                },
            );
            let key = pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
            let (pane_socket, pane_peer) = UnixStream::pair().expect("pane socket");
            let (pipe_socket, mut pipe_peer) = UnixStream::pair().expect("pipe socket");
            let mux = core.mux_borrow();
            command_test_support::install_pty(mux, key, pane_socket.into());
            command_test_support::install_pipe(mux, key, pipe_socket.into(), true, true);
            if !input.is_empty() {
                pipe_peer
                    .write_all(input)
                    .unwrap();
                let pipe = mux
                    .with_pane_process(key, |record| {
                        record
                            .io()
                            .pipe()
                            .unwrap()
                    })
                    .unwrap();
                let io = mux
                    .streams()
                    .io();
                // The fixture and its I/O loop share the table while the ordinary reader retains the input.
                let port = io.port(pipe);
                let mut io_loop = pin!(
                    port.clone()
                        .io_loop()
                );
                let mut reading = pin!(port.read());
                let received = time::timeout(
                    Duration::from_secs(2),
                    future::poll_fn(|cx| {
                        assert!(
                            io_loop
                                .as_mut()
                                .poll(cx)
                                .is_pending(),
                            "pipe closed before fixture input"
                        );
                        reading
                            .as_mut()
                            .poll(cx)
                    }),
                )
                .await
                .expect("fixture pipe input timed out");

                assert_eq!(received.unwrap(), Read::Data(input.len()));
            }
            (key, [pane_peer, pipe_peer])
        }

        /// Given a detached pipe with binary input, when output arrives, then its retained pane receives the bytes.
        #[test]
        fn pipe_input_forwards_binary_input() {
            use crate::test_fixtures as command_test_support;
            // Given

            local_runtime::run_local(|| async {
                let core = command_test_support::test_core();
                let root = core.shared_state();
                let mut driver = command_test_support::IoFixture::start(core).expect("test driver");
                let (key, _peers) = registered_pipe_pane(&root, b"in\0\xff").await;
                // When
                pipe::pipe_input(root.command_borrow(), key);
                // Then
                root.mux_borrow()
                    .with_pane_process(key, |record| {
                        let pane = record.io();
                        let io = root
                            .mux_borrow()
                            .streams()
                            .io();
                        let pty = pane
                            .pty()
                            .expect("pane stream");
                        let pipe = pane
                            .pipe()
                            .expect("pipe stream");
                        let pipe = io.port(pipe);
                        assert_eq!(
                            io.port(pty)
                                .pending_write(),
                            4
                        );
                        assert_eq!(pipe.start(), pipe.end());
                    });
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }
    }
}
