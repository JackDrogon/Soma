#![allow(unsafe_code)]

use crate::command::queue::queues::CommandQueues;
use nix::sys::signal::{SigSet, SigmaskHow};
use nix::unistd::{ForkResult, Pid, fork};
use rustix::net::{AddressFamily, SocketFlags, SocketType};

use crate::platform::PATH_BSHELL;
use crate::process::{ChildExec, PreparedExec};
use crate::process::{PipePaneSpawnData, PreparedArgv, ProcessEnvironment, pipe_pane_child_exec};

use crate::command::table::CmdResult;
use crate::kernel::error::{Error, ProcessError, Result};
use crate::kernel::model_key::PaneKey;
use crate::kernel::queue_item::QueueFlow;
use crate::mux::window::pipe_command_request::PipeCommandRequest;

use std::io;
use std::os::fd::{AsFd, OwnedFd};

use crate::command::CommandBorrow;
use crate::runtime::IoContext;
use crate::runtime::NativeEndpoint;
use crate::server::ServerIo;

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
            .unwrap_or_else(|error| crate::fatal!(error, "sigprocmask"));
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
                }) => Ok(child),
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
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::spawn_start(|| crate::process::SPAWN_PIPE_PANE);
    match rustix::net::socketpair(AddressFamily::UNIX, SocketType::STREAM, SocketFlags::empty(), None)
        .map_err(io::Error::from)
    {
        Ok(descriptors) => Ok(descriptors),
        Err(error) => {
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::spawn_parent(|| {
                (
                    crate::process::SPAWN_PIPE_PANE,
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

/// The private request step tests above command drive directly, re-exported by `command::test_support`.
#[cfg(any(test, feature = "test-support"))]
pub mod test_hooks {
    use crate::command::CommandBorrow;
    use crate::command::table::CmdResult;
    use crate::mux::window::pipe_command_request::PipeCommandRequest;
    use crate::runtime::IoContext;

    /// `commit_pipe_pane_request`.
    pub fn commit_pipe_pane_request(
        command: CommandBorrow<'_>,
        request: PipeCommandRequest,
        pane: crate::kernel::model_key::PaneKey,
        io: &mut crate::server::ServerIo<'_>,
    ) -> bool {
        super::commit_pipe_pane_request(command, request, pane, io)
    }

    /// `complete_pipe_pane_request`.
    pub fn complete_pipe_pane_request(
        command: CommandBorrow<'_>,
        request: PipeCommandRequest,
        retval: CmdResult,
        io: &mut crate::server::ServerIo<'_>,
    ) -> bool {
        super::complete_pipe_pane_request(command, request, retval, io)
    }

    /// `cancel_pipe_pane_request`.
    pub fn cancel_pipe_pane_request(
        command: CommandBorrow<'_>,
        request: PipeCommandRequest,
        io: &mut crate::server::ServerIo<'_>,
    ) -> bool {
        super::cancel_pipe_pane_request(command, request, io)
    }

    /// `fail_pipe_pane_close`.
    pub fn fail_pipe_pane_close(
        command: CommandBorrow<'_>,
        request: PipeCommandRequest,
        io: &mut crate::server::ServerIo<'_>,
    ) -> bool {
        super::fail_pipe_pane_close(command, request, io)
    }

    /// `run_pipe_pane_request`.
    pub fn run_pipe_pane_request(
        command: CommandBorrow<'_>,
        request: &PipeCommandRequest,
        io: &mut IoContext<'_>,
    ) -> CmdResult {
        super::run_pipe_pane_request(command, request, io)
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
            crate::runtime::trace::spawn_parent(|| {
                (
                    crate::process::SPAWN_PIPE_PANE,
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
            crate::runtime::trace::spawn_parent(|| (crate::process::SPAWN_PIPE_PANE, pipe_pid.as_raw(), 0));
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
    use super::*;
    use crate::command::pane::pipe::pipe_pane_endpoint_event;
    use crate::runtime::EndpointEvent;

    pub(crate) mod replacement_order {
        use super::*;
        use crate::command::queue::CmdCtx;
        use crate::command::queue::cmdq_next;
        use crate::command::table::CmdExec;
        use crate::command::test_support::finish_loading;
        use crate::command::test_support::{queue_trace, record_trace, synthetic_command};
        use crate::kernel::geometry::Size;
        use crate::language::{ArgumentParseSpec, Command, CommandSpec};
        use crate::queue::QueueState;
        use crate::queue::cmdq_get_command;
        use std::cell::RefCell;
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        static PIPE_TAIL: CommandSpec = CommandSpec {
            name: "test-pipe-tail",
            args: ArgumentParseSpec {
                template: "",
                lower: 2,
                upper: 2,
                cb: None,
            },
            ..crate::command::test_support::WAIT_ENTRY
        };

        pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[(&PIPE_TAIL, observe_pipe_tail)];

        fn observe_pipe_tail(
            command: &Command,
            context: &mut CmdCtx<'_, '_>,
        ) -> crate::command::table::CmdResult {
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
                // The synthetic tail adds a command diagnostic, but not a replacement error.
                assert!(
                    messages[0]
                        .text
                        .starts_with(b"command: test-pipe-tail ")
                );
                assert_eq!(
                    messages[1]
                        .text
                        .as_slice(),
                    b"message: socketpair error: Too many open files"
                );
            }
            crate::command::queue::queues::tests::lifecycle_traces::observe_tail(command, context)
        }

        /// Given an exited pane, when close-only or formatted pipe arguments are supplied, then exit errors win without effects.
        #[test]
        fn exited_pane_errors_before_close_only_or_format_argument_effects() {
            crate::command::test_support::run_role(|| async {
                // Given
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let window = crate::command::test_support::window(
                    core.server_borrow(),
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                let pane = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    None,
                    0,
                    Default::default(),
                );
                // Without a client, target lookup falls back to the best session, which needs an active pane.
                assert!(crate::server::pane_selection::set_active_pane(
                    core.server_borrow(),
                    window,
                    pane,
                    false
                ));
                let session = mux.with_registry_mut(|registry| {
                    crate::command::test_support::insert_session(registry, b"pipe-exited", 0, 0)
                });
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                crate::server::session_links::set_current(core.server_borrow(), session, Some(link));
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
                    let list =
                        crate::command::parser::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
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
            crate::command::test_support::run_role(|| async {
                // Given
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let window = crate::command::test_support::window(
                    core.server_borrow(),
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                let pane = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    None,
                    0,
                    Default::default(),
                );
                // Without a client, target lookup falls back to the best session, which needs an active pane.
                assert!(crate::server::pane_selection::set_active_pane(
                    core.server_borrow(),
                    window,
                    pane,
                    false
                ));
                let session = mux.with_registry_mut(|registry| {
                    crate::command::test_support::insert_session(registry, b"pipe-close", 0, 0)
                });
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                crate::server::session_links::set_current(core.server_borrow(), session, Some(link));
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
                log.set_current(crate::kernel::target::ResolvedTarget {
                    pane: Some(pane),
                    ..crate::kernel::target::ResolvedTarget::EMPTY
                });
                let command = format!("pipe-pane -t %{}", id.get());
                let list =
                    crate::command::parser::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                let clients = core.client_borrow();
                let predecessor = clients
                    .admission()
                    .append(None, cmdq_get_command(list, None));
                let predecessor = format!("{predecessor:?}");
                clients
                    .admission()
                    .append(
                        None,
                        synthetic_command(
                            core.client_borrow(),
                            &PIPE_TAIL,
                            &[b"queue continuation(pipe EOF, PTY open)", predecessor.as_bytes()],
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
                crate::command::pane_lifecycle::dispatch_lifecycle(
                    core.command_borrow(),
                    &mut driver.io_context(),
                );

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
                        .running(crate::queue::QueueOwner::Global),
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
            use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

            const CHILD_ENV: &str = "SOMA_PIPE_REPLACE_ERROR_CHILD";
            if std::env::var_os(CHILD_ENV).is_none() {
                soma_test_harness::run_isolated_child(
                    CHILD_ENV,
                    "command::pane::pipe::owned_pipe_pane_request::tests::replacement_order::replacement_socketpair_failure_retires_old_pipe_but_not_pty_before_queue_completion",
                );
                return;
            }
            crate::command::test_support::run_role(|| async {
                // Given
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let window = crate::command::test_support::window(
                    core.server_borrow(),
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                let pane = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    None,
                    0,
                    Default::default(),
                );
                // Without a client, target lookup falls back to the best session, which needs an active pane.
                assert!(crate::server::pane_selection::set_active_pane(
                    core.server_borrow(),
                    window,
                    pane,
                    false
                ));
                let session = mux.with_registry_mut(|registry| {
                    crate::command::test_support::insert_session(registry, b"pipe-replace", 0, 0)
                });
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 0).unwrap();
                crate::server::session_links::set_current(core.server_borrow(), session, Some(link));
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
                log.set_current(crate::kernel::target::ResolvedTarget {
                    pane: Some(pane),
                    ..crate::kernel::target::ResolvedTarget::EMPTY
                });
                let command = format!("pipe-pane -t %{} 'printf must-not-fork'", id.get());
                let list =
                    crate::command::parser::parse(core.command_borrow(), command.as_bytes(), None).unwrap();
                let clients = core.client_borrow();
                let predecessor = clients
                    .admission()
                    .append(None, cmdq_get_command(list, None));
                let predecessor = format!("{predecessor:?}");
                clients
                    .admission()
                    .append(
                        None,
                        synthetic_command(
                            core.client_borrow(),
                            &PIPE_TAIL,
                            &[
                                b"queue continuation(old pipe EOF, PTY open, original socketpair error)",
                                predecessor.as_bytes(),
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
                crate::command::pane_lifecycle::dispatch_lifecycle(
                    core.command_borrow(),
                    &mut driver.io_context(),
                );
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
                        .running(crate::queue::QueueOwner::Global),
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
            crate::command::test_support::run_role(|| async {
                // Given
                let owner = crate::command::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                let window = crate::command::test_support::window(
                    core.server_borrow(),
                    Size {
                        width: 20,
                        height: 5,
                    },
                );
                let pane = crate::server::pane_create::add_pane(
                    core.server_borrow(),
                    window,
                    None,
                    0,
                    Default::default(),
                );
                let (pipe, _peer) = UnixStream::pair().unwrap();
                let pid = nix::unistd::Pid::from_raw(4242);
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
                crate::process::job_check_died(
                    driver
                        .io_context()
                        .process_io()
                        .jobs_mut(),
                    pid.as_raw(),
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

    mod endpoint_routing {
        use super::*;
        use crate::kernel::geometry::Size;
        use crate::runtime::test_support;

        /// A retained pane with a pending PTY and a pipe that has read its input from a live peer.
        async fn registered_pipe_pane(
            core: &crate::command::test_support::CommandFixture,
            driver: &mut crate::command::test_support::IoFixture,
            input: &[u8],
        ) -> (PaneKey, [std::os::unix::net::UnixStream; 2]) {
            use std::os::unix::net::UnixStream;

            let window = crate::command::test_support::window(
                core.server_borrow(),
                Size {
                    width: 80,
                    height: 24,
                },
            );
            let key =
                crate::server::pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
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
            // Given
            crate::command::test_support::run_role(|| async {
                let core = crate::command::test_support::test_core();
                let root = core.shared_state();
                let mut driver = crate::command::test_support::IoFixture::start(core).expect("test driver");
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
            // Given
            crate::command::test_support::run_role(|| async {
                let core = crate::command::test_support::test_core();
                let root = core.shared_state();
                let mut driver = crate::command::test_support::IoFixture::start(core).expect("test driver");
                let (key, _peers) = registered_pipe_pane(&root, &mut driver, b"in").await;
                let source = root
                    .mux_borrow()
                    .with_pane_process(key, |record| {
                        let pane = record.io();
                        let pipe = pane
                            .pipe_endpoint()
                            .expect("pipe endpoint");
                        pipe.source()
                            .expect("opened pipe source")
                    })
                    .unwrap();
                let stale = test_support::resource_epoch(
                    source.resource(),
                    test_support::epoch(
                        source
                            .epoch()
                            .get()
                            + 1,
                    ),
                );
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
