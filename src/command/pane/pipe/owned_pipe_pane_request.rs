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
use crate::platform::bytes::build_c_string;

use std::io;
use std::os::fd::{AsFd, OwnedFd};

use crate::command::CommandBorrow;
use crate::runtime::IoContext;
use crate::runtime::ModelLink;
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
    let pipe_command = build_c_string(|output| output.bytes(pipe_command));
    // Step 2: fork with owned exec inputs and restore the parent's mask before publishing its endpoint.
    let descriptor = {
        let (parent, child) = open_pipe_socket(command, request)?;
        let prepared_argv = PreparedArgv::from_words(&[c"sh", c"-c", pipe_command.as_c_str()]);
        let argv_view = prepared_argv.child_view();
        let environment = ProcessEnvironment::capture();
        let environment_view = environment.child_view();
        let prepared_path = PreparedExec::prepare_path_for(PATH_BSHELL, environment_view);
        let prepared_exec = PreparedExec::prepare(argv_view, environment_view, &prepared_path, PATH_BSHELL);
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
    mux.with_registry_and_pane_process_mut(|registry, processes| {
        let pane = registry
            .pane_mut(request.pane())
            .expect("pipe pane disappeared");
        let io_state = processes
            .get_mut(request.pane())
            .expect("pipe pane process disappeared")
            .io_mut();
        io_state.start_pipe(NativeEndpoint::create(
            descriptor,
            ModelLink::Pane(pane.id()),
            request.pipe_from_stdout(),
            request.pipe_to_stdin(),
        ));
        let (resources, ready) = io.resources_and_endpoint_ready();
        io_state
            .pipe_endpoint_mut()
            .expect("new pipe endpoint must be owner-visible")
            .open(resources, ready);
    });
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
    crate::runtime::trace::spawn_start(|| crate::runtime::trace::SPAWN_PIPE_PANE);
    match rustix::net::socketpair(AddressFamily::UNIX, SocketType::STREAM, SocketFlags::empty(), None)
        .map_err(io::Error::from)
    {
        Ok(descriptors) => Ok(descriptors),
        Err(error) => {
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::spawn_parent(|| {
                (
                    crate::runtime::trace::SPAWN_PIPE_PANE,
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
            crate::runtime::trace::spawn_parent(|| {
                (
                    crate::runtime::trace::SPAWN_PIPE_PANE,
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
            crate::runtime::trace::spawn_parent(|| {
                (crate::runtime::trace::SPAWN_PIPE_PANE, pipe_pid.as_raw(), 0)
            });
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
    use crate::format::{FormatFlags, FormatTag, FormatTree};
    use crate::runtime::EndpointEvent;
    use crate::runtime::flow::ResourceEpoch;

    pub(crate) mod completion_order {
        use super::*;
        use crate::app::driver::{RoleDriver, run_role};
        use crate::command::queue::cmdq_next;
        use crate::command::table::CmdExec;
        use crate::command::test_support::{recorded_runs, recording_command, synthetic_command};
        use crate::control::test_support::queued_client;
        use crate::events::Events;
        use crate::events::probe;
        use crate::kernel::client_flags::ClientFlags;
        use crate::language::ArgumentParseSpec;
        use crate::language::{CmdEntryFlags, CmdList, Command, CommandId, CommandSpec, CommandTargetSpec};
        use crate::mux::session::Sessions;
        use crate::mux::window::Panes;
        use crate::queue::cmdq_get_command;
        use crate::queue::{QueueState, QueueStateFlags};
        use std::cell::Cell;
        use std::rc::Rc;

        static DEFERRED_PIPE: CommandSpec = CommandSpec {
            id: CommandId::PipePane,
            name: c"pipe-pane",
            description: c"",
            alias: None,
            args: ArgumentParseSpec {
                template: c"",
                lower: 0,
                upper: 0,
                cb: None,
            },
            usage: c"",
            source: CommandTargetSpec::NONE,
            target: CommandTargetSpec::NONE,
            flags: CmdEntryFlags::AFTER_HOOK,
        };

        static SIBLING: CommandSpec = CommandSpec {
            name: c"test-pipe-sibling",
            flags: CmdEntryFlags::empty(),
            ..DEFERRED_PIPE
        };
        static STDIN_WAIT: CommandSpec = CommandSpec {
            name: c"test-stdin-wait",
            ..SIBLING
        };

        pub(crate) static HANDLERS: &[(&CommandSpec, CmdExec)] = &[
            (&DEFERRED_PIPE, |_, context| {
                assert!(context.defer_completion());
                context.insert_hook(None, |name| name.bytes(b"test-pipe-dispatch"));
                Ok(QueueFlow::Wait)
            }),
            (&SIBLING, |_, context| {
                context.print_data(b"sibling");
                Ok(QueueFlow::Normal)
            }),
            (&STDIN_WAIT, |_, context| {
                let pane = context
                    .state()
                    .current_target()
                    .pane
                    .unwrap();
                assert!(
                    crate::command::pane::PaneInputRequest::start(
                        context.command_borrow(),
                        pane,
                        context.item_id()
                    )
                    .unwrap()
                );
                Ok(QueueFlow::Wait)
            }),
        ];

        /// C command completion fires hooks before guards and failed-group removal, then drains successors (cmd-queue.c:629-655,756-775).
        #[test]
        fn pipe_results_finish_hooks_and_guards_before_same_queue_drain() {
            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let events = core.events_borrow();
                crate::command::test_support::initialize_options(&core);
                let session = crate::client::test_support::session(&core, b"pipe-completion");
                let link = crate::command::test_support::link_window(&core, session, 0, b"pipe");
                Sessions::new(mux).pin(session, b"completion witness");
                let (pane, other) = mux.with_registry(|registry| {
                    let link = registry
                        .winlink(link)
                        .unwrap();
                    let window = link
                        .window_key()
                        .unwrap();
                    let panes = registry
                        .window(window)
                        .unwrap()
                        .panes();
                    (panes[0], panes[1])
                });
                let mut driver = RoleDriver::start(owner).unwrap();
                let clients = core.client_borrow();
                for outcome in ["close-only", "complete", "close-failure", "cancelled", "mismatched", "missing"]
                {
                    let client = queued_client(&core);
                    clients.with_registry_and_clients_mut(|models, clients| {
                        let client = clients
                            .client_mut(client)
                            .unwrap();
                        client.set_session(models.session(session));
                        client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                    });
                    let mut list = CmdList::new(
                        clients
                            .queue()
                            .list_groups(),
                        mux.widths(),
                    );
                    list.append(Command::new(&DEFERRED_PIPE, Default::default(), None, 0, Default::default()));
                    list.append(Command::new(&SIBLING, Default::default(), None, 0, Default::default()));
                    let state =
                        mux.with_registry(|_registry| QueueState::new(None, None, QueueStateFlags::CONTROL));
                    let dispatched = Rc::new(Cell::new(None));
                    let dispatched_item = Rc::clone(&dispatched);
                    let dispatch_sink = Events::new(events.dispatch()).add_sink(
                        b"test-pipe-dispatch",
                        probe::sink(move |context| {
                            dispatched_item.set(
                                context
                                    .data()
                                    .queue_item(),
                            );
                        }),
                    );
                    clients
                        .admission()
                        .append(Some(client), cmdq_get_command(Rc::new(list), Some(Rc::new(state))));
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                    let pending = dispatched
                        .get()
                        .unwrap();
                    Events::new(events.dispatch()).remove_sink(dispatch_sink);
                    let fails = !matches!(outcome, "close-only" | "complete");
                    let observed = Rc::new(Cell::new(0));
                    let hook_observed = Rc::clone(&observed);
                    let hook = if fails {
                        b"command-error".as_slice()
                    } else {
                        b"after-pipe-pane".as_slice()
                    };
                    let sink = Events::new(events.dispatch()).add_sink(
                        hook,
                        probe::sink(move |context| {
                            let server = context.server();
                            let clients = server.clients();
                            assert_eq!(
                                context
                                    .data()
                                    .queue_item(),
                                Some(pending)
                            );
                            assert!(
                                clients
                                    .admission()
                                    .is_current(pending)
                            );
                            let lines = crate::control::test_support::reply_lines(
                                clients,
                                server
                                    .control()
                                    .store(),
                                client,
                            );
                            assert!(lines[0].starts_with(b"%begin "));
                            assert_eq!(lines.len(), if fails { 2 } else { 1 });
                            hook_observed.set(hook_observed.get() + 1);
                        }),
                    );
                    let tail_observed = Rc::clone(&observed);
                    let tail_state = Rc::new(QueueState::default());
                    clients
                        .admission()
                        .append(
                            Some(client),
                            crate::command::queue::queues::tests::lifecycle_traces::tail_observer(
                                &core,
                                tail_state,
                                b"pipe-tail",
                                &[pending],
                            ),
                        );
                    let tail_sink = Events::new(events.dispatch()).add_sink(
                        b"pipe-tail",
                        probe::sink(move |context| {
                            let server = context.server();
                            assert_eq!(tail_observed.get(), 1);
                            let lines = crate::control::test_support::reply_lines(
                                server.clients(),
                                server
                                    .control()
                                    .store(),
                                client,
                            );
                            let identity = lines[0]
                                .strip_prefix(b"%begin ")
                                .unwrap();
                            let prefix = if fails {
                                b"%error ".as_slice()
                            } else {
                                b"%end ".as_slice()
                            };
                            assert_eq!(lines[if fails { 2 } else { 1 }], [prefix, identity].concat());
                            assert_eq!(
                                lines
                                    .iter()
                                    .filter(|line| line.as_slice() == b"sibling")
                                    .count(),
                                usize::from(!fails)
                            );
                            tail_observed.set(2);
                        }),
                    );
                    let target = if outcome == "missing" {
                        let missing = crate::mux::window::test_support::pane(&core, Default::default());
                        Panes::new(mux).release_pane(missing, b"pipe target removed");
                        driver.dispatch_deferred_frees();
                        assert!(mux.with_registry(|registry| {
                            registry
                                .pane(missing)
                                .is_none()
                        }));
                        missing
                    } else {
                        pane
                    };
                    let request = PipeCommandRequest::new(pending, target, None, false, false);

                    let completed = match outcome {
                        "close-only" => commit_pipe_pane_request(
                            core.command_borrow(),
                            request,
                            target,
                            &mut driver.io_context(),
                        ),
                        "complete" => complete_pipe_pane_request(
                            core.command_borrow(),
                            request,
                            Ok(QueueFlow::Normal),
                            &mut driver.io_context(),
                        ),
                        "close-failure" => {
                            fail_pipe_pane_close(core.command_borrow(), request, &mut driver.io_context())
                        }
                        "cancelled" => {
                            cancel_pipe_pane_request(core.command_borrow(), request, &mut driver.io_context())
                        }
                        "mismatched" => commit_pipe_pane_request(
                            core.command_borrow(),
                            request,
                            other,
                            &mut driver.io_context(),
                        ),
                        "missing" => commit_pipe_pane_request(
                            core.command_borrow(),
                            request,
                            target,
                            &mut driver.io_context(),
                        ),
                        _ => unreachable!(),
                    };

                    assert!(completed, "{outcome}");
                    assert_eq!(observed.get(), 2, "completion must drain before returning: {outcome}");
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                    assert_eq!(observed.get(), 2);
                    Events::new(events.dispatch()).remove_sink(sink);
                    Events::new(events.dispatch()).remove_sink(tail_sink);
                }
                Sessions::new(mux).unpin(session, b"completion witness");
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// C window_pane_input_callback resumes EOF/error completion once, including a cancelled read (window.c:2575-2588).
        #[test]
        fn stdin_eof_error_and_cancel_resume_a_waiting_queue_once() {
            use crate::client::file::ClientFiles;
            use crate::mux::window::PaneFlags;
            use std::os::unix::net::UnixStream;

            run_role(|| async {
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                crate::command::test_support::initialize_options(&core);
                let mut driver = RoleDriver::start(owner).unwrap();
                let clients = core.client_borrow();
                for outcome in ["eof", "error", "cancel"] {
                    let pane = crate::mux::window::test_support::pane(&core, Default::default());
                    core.mux_borrow()
                        .with_registry_mut(|registry| {
                            registry
                                .pane_mut(pane)
                                .unwrap()
                                .insert_flags(PaneFlags::EMPTY)
                        });
                    let (socket, _peer) = UnixStream::pair().unwrap();
                    let client = crate::client::test_support::create_client_from_fd(
                        &core,
                        socket.into(),
                        &mut driver.io_context(),
                    );
                    let state = QueueState::new(
                        Some(crate::kernel::target::ResolvedTarget {
                            pane: Some(pane),
                            ..crate::kernel::target::ResolvedTarget::EMPTY
                        }),
                        None,
                        QueueStateFlags::empty(),
                    );
                    clients
                        .admission()
                        .append(Some(client), synthetic_command(&core, &STDIN_WAIT, &[], Some(Rc::new(state))));
                    let count = Rc::new(QueueState::default());
                    clients
                        .admission()
                        .append(Some(client), recording_command(&core, Rc::clone(&count), b"tail"));
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                    let file = clients
                        .files()
                        .with_registry(|registry| {
                            registry
                                .client_file_keys_all()
                                .next()
                                .unwrap()
                        });
                    let files = ClientFiles::new(clients);
                    if outcome == "cancel" {
                        files.cancel(file);
                    }
                    let result = if outcome == "error" {
                        Err(io::Error::from(rustix::io::Errno::IO))
                    } else {
                        Ok(())
                    };
                    assert!(files.fire_done(file, result));
                    assert!(!files.fire_done(file, Ok(())), "duplicate terminal delivery must be rejected");
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                    assert_eq!(recorded_runs(&count, b"tail"), 0);

                    let mut remaining = driver.file_done_turn_cutoff();
                    driver.dispatch_file_work(&mut remaining);

                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                    assert_eq!(recorded_runs(&count, b"tail"), 1, "{outcome}");
                    assert!(!files.fire_done(file, Ok(())));
                    assert_eq!(
                        clients
                            .files()
                            .with_registry(|registry| registry
                                .client_file_keys_all()
                                .count()),
                        0
                    );
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    pub(crate) mod replacement_order {
        use super::*;
        use crate::command::queue::CmdCtx;
        use crate::command::queue::cmdq_next;
        use crate::command::table::CmdExec;
        use crate::command::test_support::{queue_trace, record_trace, synthetic_command};
        use crate::config::test_support::finish_loading;
        use crate::kernel::geometry::Size;
        use crate::language::{ArgumentParseSpec, Command, CommandSpec};
        use crate::queue::QueueState;
        use crate::queue::cmdq_get_command;
        use std::cell::RefCell;
        use std::io::Read;
        use std::os::unix::net::UnixStream;
        use std::rc::Rc;

        static PIPE_TAIL: CommandSpec = CommandSpec {
            name: c"test-pipe-tail",
            args: ArgumentParseSpec {
                template: c"",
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
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                finish_loading(&core, &mut driver.io_context());
                let window = crate::command::test_support::window(
                    &core,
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
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                finish_loading(&core, &mut driver.io_context());
                let window = crate::command::test_support::window(
                    &core,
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
                    pane.install_endpoint(NativeEndpoint::create(pty.into(), ModelLink::Pane(id), true, true));
                    pane.start_pipe(NativeEndpoint::create(pipe.into(), ModelLink::Pane(id), true, true));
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
                            &core,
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
                let output = std::process::Command::new("/usr/bin/timeout")
                    .args([
                        "--signal=TERM", "--kill-after=1s", "10s", "/usr/bin/bwrap",
                        "--unshare-all", "--die-with-parent", "--new-session", "--ro-bind", "/", "/",
                        "--tmpfs", "/tmp", "--proc", "/proc", "--dev", "/dev", "--clearenv",
                        "--setenv", "PATH", "/bin:/usr/bin", "--setenv", CHILD_ENV, "1",
                    ])
                    .arg(std::env::current_exe().unwrap())
                    .args([
                        "--exact",
                    "command::pane::pipe::owned_pipe_pane_request::tests::replacement_order::replacement_socketpair_failure_retires_old_pipe_but_not_pty_before_queue_completion",
                        "--nocapture", "--test-threads=1",
                    ])
            .current_dir(std::path::Path::new(env!("SOMA_REPO_ROOT")).join("_ref/tmp"))
                    .output().unwrap();
                assert!(
                    output
                        .stdout
                        .windows(b"running 1 test".len())
                        .any(|bytes| bytes == b"running 1 test"),
                    "{output:?}"
                );
                assert!(
                    output
                        .status
                        .success(),
                    "isolated replacement test: {output:?}"
                );
                return;
            }
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                finish_loading(&core, &mut driver.io_context());
                let window = crate::command::test_support::window(
                    &core,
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
                    pane.install_endpoint(NativeEndpoint::create(pty.into(), ModelLink::Pane(id), true, true));
                    pane.start_pipe(NativeEndpoint::create(pipe.into(), ModelLink::Pane(id), true, true));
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
                            &core,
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
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mux = core.mux_borrow();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                let window = crate::command::test_support::window(
                    &core,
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
                let id = mux.with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .id()
                });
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
                    pane.start_pipe(NativeEndpoint::create(pipe.into(), ModelLink::Pane(id), true, true));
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

    mod error_text {
        use super::*;
        use crate::command::queue::cmdq_next;
        use crate::config::test_support::finish_loading;
        use crate::kernel::geometry::Size;

        /// Given an exhausted descriptor limit, when pipe-pane and a format job start, then their errors stay exact.
        #[test]
        fn descriptor_exhaustion_preserves_user_visible_errors() {
            use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

            const CHILD_ENV: &str = "SOMA_PIPE_PANE_ERROR_CHILD";
            if std::env::var_os(CHILD_ENV).is_none() {
                let output = std::process::Command::new("/usr/bin/timeout")
                    .args([
                        "--signal=TERM",
                        "--kill-after=1s",
                        "10s",
                        "/usr/bin/bwrap",
                        "--unshare-all",
                        "--die-with-parent",
                        "--new-session",
                        "--ro-bind",
                        "/",
                        "/",
                        "--tmpfs",
                        "/tmp",
                        "--proc",
                        "/proc",
                        "--dev",
                        "/dev",
                        "--clearenv",
                        "--setenv",
                        "PATH",
                        "/bin:/usr/bin",
                        "--setenv",
                        CHILD_ENV,
                        "1",
                    ])
                    .arg(std::env::current_exe().expect("test executable"))
                    .args([
                        "--exact",
                        "command::pane::pipe::owned_pipe_pane_request::tests::error_text::descriptor_exhaustion_preserves_user_visible_errors",
                        "--nocapture",
                        "--test-threads=1",
                    ])
                    .output()
                    .expect("isolated error test");
                assert!(
                    output
                        .stdout
                        .windows(b"running 1 test".len())
                        .any(|bytes| bytes == b"running 1 test"),
                    "isolated child did not run the requested test: {output:?}"
                );
                assert!(
                    output
                        .status
                        .success(),
                    "isolated error test failed: {output:?}"
                );
                return;
            }

            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(owner).expect("test driver");
                finish_loading(&core, &mut driver.io_context());
                let globals = core
                    .mux_borrow()
                    .globals();
                for name in [b"message-limit".as_slice(), b"default-terminal"] {
                    globals
                        .global_options()
                        .borrow_mut()
                        .set_default(crate::config::options::OptionDef::find(name).expect("test option"), None);
                }
                let pane = crate::mux::window::test_support::pane(&core, Size::default());
                let item = core
                    .client_borrow()
                    .admission()
                    .append(None, crate::command::test_support::empty_command(&core));
                let request = PipeCommandRequest::new(
                    item,
                    pane,
                    Some(
                        b"printf job"
                            .as_slice()
                            .into(),
                    ),
                    false,
                    true,
                );
                let mut tree =
                    FormatTree::new(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
                assert!(
                    tree.expand(b"#(printf job)")
                        .is_empty()
                );
                let limit = getrlimit(Resource::Nofile);
                setrlimit(
                    Resource::Nofile,
                    Rlimit {
                        current: Some(0),
                        ..limit
                    },
                )
                .expect("limit descriptors");
                // When
                let result = run_pipe_pane_request(
                    core.command_borrow(),
                    &request,
                    driver
                        .io_context()
                        .io(),
                );
                driver.dispatch_format_starts(&mut 16);
                setrlimit(Resource::Nofile, limit).expect("restore descriptors");
                // Then
                assert!(result.is_err());
                let messages = core
                    .ui_borrow()
                    .message_log()
                    .newest_first();
                assert_eq!(
                    messages[0]
                        .text
                        .as_slice(),
                    b"message: socketpair error: Too many open files"
                );
                assert_eq!(tree.expand(b"#(printf job)"), b"<'printf job' didn't start>");
                cmdq_next(core.command_borrow(), None, &mut driver.io_context());
                driver
                    .shutdown()
                    .await
                    .expect("test shutdown");
            })
            .expect("test runtime");
        }
    }

    mod endpoint_routing {
        use super::*;
        use crate::kernel::geometry::Size;
        use crate::kernel::identity::IoEpoch;
        use crate::runtime::test_support::receive_input;

        /// Given an open pipe and a pending PTY, when dispatch services binary pipe input, then only its pane queues it.
        #[test]
        fn dispatch_routes_pipe_output_to_its_pane() {
            use std::io::Write;
            use std::time::Duration;

            // Given
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_support::test_core();
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
                let (key, [_pane_peer, mut pipe_peer]) = registered_pipe_pane(&root, &mut driver, b"").await;
                let mux = root.mux_borrow();
                mux.with_pane_process_mut(key, |record| {
                    let pane = record.io_mut();
                    let mut io = driver.io_context();
                    let (resources, ready) = io
                        .io()
                        .resources_and_endpoint_ready();
                    pane.pipe_endpoint_mut()
                        .expect("pipe endpoint")
                        .open(resources, ready);
                });

                // When
                pipe_peer
                    .write_all(b"in\0\xff")
                    .expect("binary pipe input");
                for _ in 0..16 {
                    if let Ok(progress) =
                        tokio::time::timeout(Duration::from_millis(250), driver.wait_for_progress()).await
                    {
                        progress.expect("endpoint progress");
                    }
                    driver.dispatch_endpoints();
                    if mux
                        .with_pane_process(key, |record| {
                            let pane = record.io();
                            pane.endpoint()
                                .expect("pane endpoint")
                                .pending_write_bytes()
                                == 4
                        })
                        .unwrap()
                    {
                        break;
                    }
                }

                // Then
                mux.with_pane_process(key, |record| {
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

        /// A retained pane with a pending PTY and a pipe that has read its input from a live peer.
        async fn registered_pipe_pane(
            core: &crate::app::core::CoreState,
            driver: &mut crate::app::driver::RoleDriver,
            input: &[u8],
        ) -> (PaneKey, [std::os::unix::net::UnixStream; 2]) {
            use std::os::unix::net::UnixStream;

            let window = crate::command::test_support::window(
                core,
                Size {
                    width: 80,
                    height: 24,
                },
            );
            let key =
                crate::server::pane_create::add_pane(core.server_borrow(), window, None, 0, Default::default());
            let (pane_socket, pane_peer) = UnixStream::pair().expect("pane socket");
            let (pipe_socket, mut pipe_peer) = UnixStream::pair().expect("pipe socket");
            let id = core
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .pane(key)
                        .expect("pipe pane")
                        .id()
                });
            let mut pipe = NativeEndpoint::create(pipe_socket.into(), ModelLink::Pane(id), true, true);
            if !input.is_empty() {
                receive_input(driver, |edit| edit(&mut pipe), &mut pipe_peer, input).await;
            }
            core.mux_borrow()
                .with_pane_process_mut(key, |record| {
                    let pane = record.io_mut();
                    pane.install_endpoint(NativeEndpoint::create(
                        pane_socket.into(),
                        ModelLink::Pane(id),
                        true,
                        true,
                    ));
                    pane.start_pipe(pipe);
                });
            (key, [pane_peer, pipe_peer])
        }

        /// Given a detached pipe with binary input, when output arrives, then its retained pane receives the bytes.
        #[test]
        fn matched_sources_forward_binary_input() {
            // Given
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_support::test_core();
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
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
            crate::app::driver::run_role(|| async {
                let core = crate::app::core::test_support::test_core();
                let root = core.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(core).expect("test driver");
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
                let stale = ResourceEpoch::new(
                    source.resource(),
                    IoEpoch::new(
                        source
                            .epoch()
                            .get()
                            + 1,
                    )
                    .expect("foreign epoch"),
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
