#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]
#![allow(
    clippy::multiple_unsafe_ops_per_block,
    reason = "fork and exec sequences share one async-signal-safety argument per block"
)]

use std::io;
use std::os::fd::{AsFd, OwnedFd};

use nix::sys::signal::{SigSet, SigmaskHow};
use nix::unistd::{ForkResult, fork};
use rustix::process::Pid;
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::executor::CmdResult;
use soma_command::queue::queues::CommandQueues;
use soma_kernel::error::{Error, ProcessError, Result};
use soma_kernel::model_key::PaneKey;
use soma_kernel::queue_item::QueueFlow;
use soma_mux::window::pipe_command_request::PipeCommandRequest;
use soma_platform::defaults::PATH_BSHELL;
use soma_process::pipe_pane_spawn_data::{PipePaneSpawnData, pipe_pane_child_exec};
use soma_process::prepared_argv::PreparedArgv;
use soma_process::prepared_exec::{ChildExec, PreparedExec};
use soma_process::process_environment::ProcessEnvironment;
use soma_runtime::io_context::IoContext;
use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
#[cfg(feature = "usdt-probes")]
use soma_runtime::trace;
use soma_server::server_io::ServerIo;

/// Commits a request after any previous endpoint is closed: validates the pane, prepares fork/exec,
/// restores the parent signal mask, and installs the new native endpoint. Reports missing targets,
/// socketpair or fork failures to the retained queue item; close-only requests need no process.
pub(super) fn run_pipe_pane_request(
    command: CommandBorrow<'_>,
    request: &PipeCommandRequest,
    io: &mut IoContext<'_>,
) -> CmdResult {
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
    // Step 2: fork with owned exec inputs and restore the parent's mask before publishing its endpoint.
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
            .unwrap_or_else(|error| soma_platform::fatal!(error, "sigprocmask"));
        let spawn_data = PipePaneSpawnData::prepare(
            ChildExec::borrowed(&prepared_exec),
            oldset,
            [parent.as_fd(), child.as_fd()],
            request.pipe_to_stdin(),
            request.pipe_from_stdout(),
        );
        // SAFETY: prepared exec views and masks stay live in both fork branches.
        // Only the parent resumes Rust; the child immediately execs or _exits without allocation or Drop.
        let fork_result = unsafe {
            match fork() {
                Ok(ForkResult::Child) => pipe_pane_child_exec(&spawn_data),
                Ok(ForkResult::Parent {
                    child,
                }) => Ok(Pid::from_raw(child.as_raw()).expect("fork returned a positive child pid")),
                Err(error) => Err(error),
            }
        }
        .map_err(io::Error::from);
        record_pipe_fork(command, request, fork_result, &oldset)?;
        drop(child);
        parent
    };
    // Step 3: install the parent endpoint only after fork bookkeeping and child-FD release.
    // `-O` writes pane output to the pipe; `-I` reads the pipe into the pane.
    mux.with_pane_process_mut(request.pane(), |record| {
        let io_state = record.io_mut();
        io_state.start_pipe(NativeEndpoint::create(
            descriptor,
            request.pipe_from_stdout(),
            request.pipe_to_stdin(),
        ));
        let (resources, ready) = io.resources_and_endpoint_ready();
        io_state
            .pipe_endpoint_mut()
            .expect("new pipe endpoint must be owner-visible")
            .open(resources, ready);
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
    trace::spawn_start(|| soma_process::SPAWN_PIPE_PANE);
    match UnixStream::pair() {
        Ok((parent, child)) => Ok((parent.into(), child.into())),
        Err(error) => {
            #[cfg(feature = "usdt-probes")]
            trace::spawn_parent(|| {
                (
                    soma_process::SPAWN_PIPE_PANE,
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
    fork_result: io::Result<Pid>,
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
                    soma_process::SPAWN_PIPE_PANE,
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
            trace::spawn_parent(|| (soma_process::SPAWN_PIPE_PANE, pipe_pid.as_raw_pid(), 0));
            let _ = oldset.thread_set_mask();
            Ok(())
        }
    }
}

/// Runs a deferred replacement only for its original pane, drops the request, then completes/drains
/// its queue. Returns whether a pending item was completed; mismatched targets are reported as lost.
pub(crate) fn commit_pipe_pane_request(
    command: CommandBorrow<'_>,
    request: PipeCommandRequest,
    pane: PaneKey,
    io: &mut ServerIo<'_>,
) -> bool {
    let item = request.item();
    let retval = if pane == request.pane() {
        run_pipe_pane_request(command, &request, io.io())
    } else {
        let error = Error::from(ProcessError::PipePaneTargetGone);
        CommandQueues::new(command)
            .item(item)
            .report(&error);
        Err(error)
    };
    drop(request);
    CommandQueues::new(command).complete_pending(item, retval, io)
}

/// Drops the request before completing its queue item with the supplied result, allowing queue re-entry.
/// Returns `false` for a still-waiting result or an item without pending completion.
pub(crate) fn complete_pipe_pane_request(
    command: CommandBorrow<'_>,
    request: PipeCommandRequest,
    retval: CmdResult,
    io: &mut ServerIo<'_>,
) -> bool {
    let item = request.item();
    drop(request);
    CommandQueues::new(command).complete_pending(item, retval, io)
}

/// Reports a lost pipe target and completes its deferred item as failed; returns whether completion ran.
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

/// Reports endpoint-close failure and completes the deferred item as failed; returns whether completion ran.
pub(crate) fn fail_pipe_pane_close(
    command: CommandBorrow<'_>,
    request: PipeCommandRequest,
    io: &mut ServerIo<'_>,
) -> bool {
    let error = Error::from(ProcessError::PipePaneEndpointClose);
    CommandQueues::new(command)
        .item(request.item())
        .report(&error);
    complete_pipe_pane_request(command, request, Err(error), io)
}
#[cfg(test)]
pub(crate) mod tests {
    use soma_runtime::native_endpoint::native_endpoint::EndpointEvent;
    use soma_test_harness::local_runtime;

    use super::*;
    use crate::pane::pipe::pipe::pipe_pane_endpoint_event;

    pub(crate) mod replacement_order {
        use std::cell::RefCell;
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        use soma_command::queue::cmd_ctx::CmdCtx;
        use soma_command::queue::executor::Executor;
        use soma_command::queue::queues::cmdq_next;
        use soma_kernel::geometry::Size;
        use soma_language::command::Command;
        use soma_language::command_id::CommandId;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_state::QueueState;

        use super::*;
        use crate::test_fixtures::{CommandFixture, finish_loading, mock, queue_trace, record_trace};

        static EXECUTOR: Executor = Executor::new(
            |id, command, context| match id {
                CommandId::WaitFor => observe_pipe_tail(command, context),
                _ => mock::handler(id, command, context),
            },
            mock::continuation,
            mock::file_event,
            mock::prompt_input,
        );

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
                        io.pipe_endpoint()
                            .is_none()
                    );
                    let pty = io
                        .endpoint()
                        .unwrap();
                    assert!(
                        pty.descriptor()
                            .is_some()
                    );
                    assert!(
                        pty.source()
                            .is_some()
                    );
                });
            let io = context.io();
            assert!(
                io.process_io()
                    .jobs()
                    .is_empty()
            );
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
                        .get_mut(pane)
                        .unwrap()
                        .process_mut();
                    let pane = registry
                        .pane_mut(pane)
                        .unwrap();
                    pane.record_exit_status(process, 0);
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
                    let mut io = driver.io_context();
                    assert!(
                        io.process_io()
                            .jobs()
                            .is_empty()
                    );
                    mux.with_registry_and_pane_process(|registry, processes| {
                        let process = processes
                            .get(pane)
                            .unwrap()
                            .process();
                        let pane = registry
                            .pane(pane)
                            .unwrap();
                        assert!(
                            processes
                                .get(pane.model_key())
                                .unwrap()
                                .io()
                                .pipe_endpoint()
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
            use soma_kernel::target;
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
                mux.with_pane_process_mut(pane, |record| {
                    let pane = record.io_mut();
                    pane.install_endpoint(NativeEndpoint::create(pty.into(), true, true));
                    pane.start_pipe(NativeEndpoint::create(pipe.into(), true, true));
                    let mut io = driver.io_context();
                    let (resources, ready) = io
                        .io()
                        .resources_and_endpoint_ready();
                    pane.endpoint_mut()
                        .unwrap()
                        .open(resources, ready);
                    pane.pipe_endpoint_mut()
                        .unwrap()
                        .open(resources, ready);
                });
                let log = Rc::new(QueueState::default());
                log.set_current(target::ResolvedTarget {
                    pane: Some(pane),
                    ..target::ResolvedTarget::EMPTY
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
                    assert!(
                        pane.pipe_endpoint()
                            .unwrap()
                            .descriptor()
                            .is_some()
                    );
                    assert!(
                        pane.endpoint()
                            .unwrap()
                            .descriptor()
                            .is_some()
                    );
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
            use soma_kernel::target;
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
                mux.with_pane_process_mut(pane, |record| {
                    let pane = record.io_mut();
                    pane.install_endpoint(NativeEndpoint::create(pty.into(), true, true));
                    pane.start_pipe(NativeEndpoint::create(pipe.into(), true, true));
                    let mut io = driver.io_context();
                    let (resources, ready) = io
                        .io()
                        .resources_and_endpoint_ready();
                    pane.endpoint_mut()
                        .unwrap()
                        .open(resources, ready);
                    pane.pipe_endpoint_mut()
                        .unwrap()
                        .open(resources, ready);
                });
                let log = Rc::new(QueueState::default());
                log.set_current(target::ResolvedTarget {
                    pane: Some(pane),
                    ..target::ResolvedTarget::EMPTY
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
                    assert!(
                        pane.pipe_endpoint()
                            .unwrap()
                            .descriptor()
                            .is_some()
                    );
                    assert!(
                        pane.endpoint()
                            .unwrap()
                            .descriptor()
                            .is_some()
                    );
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

        /// Given a pane cursor and pipe PID, when pipe ownership is installed then opened, then its snapshot is stable and no Job is registered.
        #[test]
        fn start_pipe_snapshots_offset_before_open_and_pipe_pid_is_not_a_job() {
            use soma_process::job_registry;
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
                let pid = Pid::from_raw(4242).unwrap();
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
                let mut io = driver.io_context();
                assert!(
                    io.process_io()
                        .jobs()
                        .is_empty()
                );
                log.borrow_mut()
                    .push("pipe PID stored(no Job)");
                mux.with_pane_process_mut(pane, |record| {
                    let pane = record.io_mut();
                    pane.start_pipe(NativeEndpoint::create(pipe.into(), true, true));
                    assert_eq!(
                        pane.pipe_offset()
                            .used(),
                        17
                    );
                    assert!(
                        pane.pipe_endpoint()
                            .unwrap()
                            .source()
                            .is_none()
                    );
                    log.borrow_mut()
                        .push("start_pipe(offset snapshotted, endpoint unopened)");
                    pane.output_offset_mut()
                        .set_used(23);
                    let mut io = driver.io_context();
                    let (resources, ready) = io
                        .io()
                        .resources_and_endpoint_ready();
                    pane.pipe_endpoint_mut()
                        .unwrap()
                        .open(resources, ready);
                    assert!(
                        pane.pipe_endpoint()
                            .unwrap()
                            .source()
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
                        .push("endpoint opened(snapshot unchanged)");
                });

                // Then
                let mut io = driver.io_context();
                assert!(
                    io.process_io()
                        .jobs()
                        .is_empty()
                );
                job_registry::job_check_died(
                    driver
                        .io_context()
                        .process_io()
                        .jobs_mut(),
                    pid.as_raw_pid(),
                    0,
                );
                let mut io = driver.io_context();
                assert!(
                    io.process_io()
                        .jobs()
                        .is_empty()
                );
                assert_eq!(
                    *log.borrow(),
                    [
                        "pipe PID stored(no Job)",
                        "start_pipe(offset snapshotted, endpoint unopened)",
                        "endpoint opened(snapshot unchanged)",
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

        use soma_command::parser::entry;
        use soma_command::queue::cmd_ctx::CmdCtx;
        use soma_command::queue::executor::{CmdResult, Executor};
        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::option_owner::OptionOwner;
        use soma_control::control_clients::ControlClients;
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_kernel::client_flags::ClientFlags;
        use soma_kernel::deferred_free::DeferredFree;
        use soma_kernel::queue_item::QueueFlow;
        use soma_language::command::Command;
        use soma_language::command_id::CommandId;
        use soma_mux::window::pane_close_set::PaneCloseAction;
        use soma_mux::window::panes::Panes;
        use soma_mux::window::pipe_command_request::PipeCommandRequest;
        use soma_mux::window::windows::Windows;
        use soma_queue::queue_item_batch::cmdq_get_command;
        use soma_queue::queue_owner::QueueOwner;
        use soma_queue::queue_state::{QueueState, QueueStateFlags};
        use soma_runtime::native_endpoint::native_endpoint::NativeEndpoint;
        use soma_server::event_dispatch::{self, SinkExecutor};
        use soma_server::server_borrow::ServerBorrow;
        use soma_server::window_lifecycle;
        use soma_test_harness::local_runtime;

        use crate::pane::pipe::owned_pipe_pane_request;
        use crate::test_fixtures;
        use crate::test_fixtures::root::{clients, control, pane};
        use crate::test_fixtures::{CommandFixture, IoFixture, mock, queue_trace, record_trace};

        static EXECUTOR: Executor = Executor::new(
            |id, command, context| match id {
                CommandId::WaitFor => observe_queue_step(command, context),
                _ => mock::command(id, command, context),
            },
            mock::continuation,
            mock::file_event,
            mock::prompt_input,
        );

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

        /// Deferred pipe results finish hooks and guards before draining successors in the same call.
        #[test]
        fn pipe_results_finish_hooks_and_guards_before_same_queue_drain() {
            local_runtime::run_local(|| async {
                for outcome in ["close-only", "complete", "close-failure", "cancelled", "mismatched", "missing"]
                {
                    // Step 1: a real replacement command waits on an existing pipe endpoint.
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
                    mux.with_pane_process_mut(target, |record| {
                        let pane = record.io_mut();
                        pane.install_endpoint(NativeEndpoint::create(pty.into(), true, true));
                        pane.start_pipe(NativeEndpoint::create(pipe.into(), true, true));
                        let mut io = driver.io_context();
                        let (resources, ready) = io
                            .io()
                            .resources_and_endpoint_ready();
                        pane.endpoint_mut()
                            .unwrap()
                            .open(resources, ready);
                        pane.pipe_endpoint_mut()
                            .unwrap()
                            .open(resources, ready);
                    });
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
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                    let pending = clients
                        .queue()
                        .with_queue(QueueOwner::Client(client), |queue| queue.current())
                        .unwrap();
                    assert!(queue_trace(&log).is_empty(), "{outcome}");

                    // Step 2: take the request through the same close barrier API as pane lifecycle dispatch.
                    let completion = Panes::new(mux)
                        .step_pane_lifecycle(
                            target,
                            driver
                                .io_context()
                                .io()
                                .resources_mut(),
                        )
                        .expect("existing pipe closes before its replacement is committed");
                    Panes::finish_pane_close_set(mux, completion.close);
                    let PaneCloseAction::PipeCommand(queued) = completion.action else {
                        panic!("pipe-pane must queue a pipe command");
                    };
                    assert_eq!(queued.item(), pending);
                    assert_eq!(
                        queued
                            .command()
                            .map(|command| command.as_slice()),
                        Some(b"cat".as_slice())
                    );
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
                    let request = PipeCommandRequest::new(pending, target, None, false, false);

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
                        "close-failure" => {
                            owned_pipe_pane_request::fail_pipe_pane_close(command, request, &mut io)
                        }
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
                        assert_eq!(
                            lines[1],
                            if outcome == "close-failure" {
                                b"pipe-pane failed: endpoint close failed".as_slice()
                            } else {
                                b"pipe-pane failed: target no longer exists".as_slice()
                            }
                        );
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

    mod endpoint_routing {
        use std::os::unix::net;

        use soma_kernel::geometry::Size;
        use soma_server::pane_create;

        use super::*;
        use crate::test_fixtures as command_test_support;

        /// A retained pane with a pending PTY and a pipe that has read its input from a live peer.
        async fn registered_pipe_pane(
            core: &command_test_support::CommandFixture,
            driver: &mut command_test_support::IoFixture,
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
            let (pipe_socket, pipe_peer) = UnixStream::pair().expect("pipe socket");
            let mut pipe = NativeEndpoint::create(pipe_socket.into(), true, true);
            if !input.is_empty() {
                // The endpoint is fresh, so its ingress is empty; how it reads the bytes is not under test. It is
                // opened as a read would have opened it, since the tests address its source.
                pipe.restore_ingress(input.to_vec());
                let mut io = driver.io_context();
                let (resources, ready) = io
                    .io()
                    .resources_and_endpoint_ready();
                pipe.open(resources, ready);
            }
            core.mux_borrow()
                .with_pane_process_mut(key, |record| {
                    let pane = record.io_mut();
                    pane.install_endpoint(NativeEndpoint::create(pane_socket.into(), true, true));
                    pane.start_pipe(pipe);
                });
            (key, [pane_peer, pipe_peer])
        }

        /// Given a detached pipe with binary input, when output arrives, then its retained pane receives the bytes.
        #[test]
        fn matched_sources_forward_binary_input() {
            use crate::test_fixtures as command_test_support;
            // Given

            local_runtime::run_local(|| async {
                let core = command_test_support::test_core();
                let root = core.shared_state();
                let mut driver = command_test_support::IoFixture::start(core).expect("test driver");
                let (key, _peers) = registered_pipe_pane(&root, &mut driver, b"in\0\xff").await;
                let source = root
                    .mux_borrow()
                    .with_pane_process(key, |record| {
                        let pipe = record
                            .io()
                            .pipe_endpoint()
                            .expect("pipe endpoint");
                        pipe.source()
                            .expect("opened pipe source")
                    })
                    .unwrap();
                // When
                pipe_pane_endpoint_event(root.command_borrow(), key, source, &EndpointEvent::Output);
                // Then
                root.mux_borrow()
                    .with_pane_process(key, |record| {
                        let pane = record.io();
                        assert_eq!(
                            pane.endpoint()
                                .expect("pane endpoint")
                                .pending_write_bytes(),
                            4
                        );
                        assert!(
                            pane.pipe_endpoint()
                                .expect("pipe endpoint")
                                .ingress()
                                .is_empty()
                        );
                    });
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }

        /// Given buffered pipe input, when a stale source is routed, then neither the pipe nor PTY is changed.
        #[test]
        fn stale_sources_leave_the_pane_untouched() {
            use crate::test_fixtures as command_test_support;
            // Given

            local_runtime::run_local(|| async {
                let core = command_test_support::test_core();
                let root = core.shared_state();
                let mut driver = command_test_support::IoFixture::start(core).expect("test driver");
                let (key, _peers) = registered_pipe_pane(&root, &mut driver, b"in").await;
                let (socket, _peer) = net::UnixStream::pair().unwrap();
                let mut retired = NativeEndpoint::create(socket.into(), true, true);
                let stale = {
                    let mut io = driver.io_context();
                    let (resources, ready) = io
                        .io()
                        .resources_and_endpoint_ready();
                    retired.open(resources, ready);
                    let source = retired
                        .source()
                        .expect("opened endpoint source");
                    // Close through the owner so its polling lease is released before retirement.
                    NativeEndpoint::begin_close_set(resources, &mut [&mut retired]).unwrap();
                    source
                };
                // When
                pipe_pane_endpoint_event(root.command_borrow(), key, stale, &EndpointEvent::Output);
                // Then
                root.mux_borrow()
                    .with_pane_process(key, |record| {
                        let pane = record.io();
                        assert_eq!(
                            pane.pipe_endpoint()
                                .expect("pipe endpoint")
                                .ingress(),
                            b"in",
                            "stale source consumed input"
                        );
                        assert_eq!(
                            pane.endpoint()
                                .expect("pane endpoint")
                                .pending_write_bytes(),
                            0,
                            "stale source queued PTY input"
                        );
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
