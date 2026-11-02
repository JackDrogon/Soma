use rustix::termios::Winsize;
use soma_child::shell_spawn::ShellCommand;
use soma_client::file::file_transport::FileEventSender;
use soma_id::identity::JobId;
use soma_id::model_key::ClientKey;
use soma_job::job::{JobFlags, JobNotifications};
use soma_job::job_io::JobIo;
use soma_job::job_launch::{JobLaunch, admit_launch};
use soma_runtime::flow::core_flow_state::IoTaskExit;
use soma_runtime::flow::data_entry_sender::DataEntrySender;
use soma_runtime::io_context::IoContext;
use soma_runtime::io_resources::io_resources::{IoResources, IoTaskKind, TaskMetadata};
use soma_tty::client_tty::tty_driver::{TtyDriveOutcome, TtyTransport};
use soma_tty::driver::tty_restore::TtyRestore;
use soma_tty::driver::tty_transport::TtyEventSender;
use tokio::task::JoinSet;

use super::server_borrow::ServerBorrow;
use crate::job_launch;
use crate::job_launch::JobSpec;
use crate::tty_lifecycle::{TtyLifecycle, TtyStopStep};

/// Borrows process I/O and server event routes for synchronous server orchestration.
pub struct ServerIo<'a> {
    process_io: JobIo<'a>,
    tty_events: &'a TtyEventSender,
    file_events: &'a FileEventSender,
}

/// Owned terminal work supervised by the role, with no root retained by either task.
enum TtyTask {
    Active(TtyTransport),
    Restore(TtyRestore),
}

impl TtyTask {
    /// Runs one admitted terminal task until its write fence is ready for join observation.
    async fn run(self) -> IoTaskExit {
        match self {
            Self::Active(transport) => {
                transport
                    .run()
                    .await
            }
            Self::Restore(restore) => {
                restore
                    .run()
                    .await
            }
        }
    }
}

impl<'a> ServerIo<'a> {
    /// Assembles server routes around their process block without cloning or retaining a root.
    pub fn new(process_io: JobIo<'a>, tty_events: &'a TtyEventSender, file_events: &'a FileEventSender) -> Self {
        Self {
            process_io,
            tty_events,
            file_events,
        }
    }

    /// Borrows process facilities for a narrower operation.
    pub fn process_io(&mut self) -> &mut JobIo<'a> {
        &mut self.process_io
    }

    /// Borrows runtime facilities directly for an operation with no process requirements.
    pub fn io(&mut self) -> &mut IoContext<'a> {
        self.process_io
            .io()
    }

    /// Borrows the file event route independently of the mutable runtime block.
    pub fn file_events(&self) -> &'a FileEventSender {
        self.file_events
    }

    /// Splits terminal resources, routes and supervision without cloning before startup admission.
    pub(crate) fn tty_task_parts(
        &mut self,
    ) -> (&mut IoResources, &TtyEventSender, &DataEntrySender, &mut JoinSet<IoTaskExit>) {
        let (resources, data, tasks) = self
            .process_io
            .io()
            .task_parts();
        (resources, self.tty_events, data, tasks)
    }

    /// Drives terminal lifecycle synchronously; only owned transports enter the join set.
    pub(crate) fn drive_tty(&mut self, server: ServerBorrow<'_>, key: ClientKey) -> TtyDriveOutcome {
        let (resources, events, data, tasks) = self.tty_task_parts();
        let mut lifecycle = TtyLifecycle::new(server, key, resources, events, data);
        // Step 1: startup commits only after admission; failed attempts skip output and stop.
        match lifecycle.prepare_start() {
            Ok(Some((transport, commit))) => {
                let metadata = TaskMetadata::new(commit.source(), IoTaskKind::ChunkedWriter);
                let task = TtyTask::Active(transport);
                if IoContext::try_spawn_io_task(lifecycle.resources_mut(), tasks, metadata, task.run()).is_err()
                {
                    return TtyDriveOutcome::None;
                }
                lifecycle.commit_start(commit);
            }
            Ok(None) => {}
            Err(_) => return TtyDriveOutcome::None,
        }
        // Step 2: restoration commits only after its owned task enters supervision.
        match lifecycle.stop() {
            TtyStopStep::Complete(outcome) => outcome,
            TtyStopStep::Restore {
                source,
                intent,
                task,
            } => {
                let metadata = TaskMetadata::new(source, IoTaskKind::QuiesceTask);
                let task = TtyTask::Restore(*task);
                if IoContext::try_spawn_io_task(lifecycle.resources_mut(), tasks, metadata, task.run()).is_ok() {
                    lifecycle.commit_restore(intent);
                }
                TtyDriveOutcome::None
            }
        }
    }

    /// Starts a shell job; `None` covers shutdown and every startup failure, which callers report as not started.
    /// Shutdown is rejected before server preparation reads environment, shell or home.
    pub fn run_job(
        &mut self,
        server: ServerBorrow<'_>,
        spec: JobSpec<'_>,
        notifications: JobNotifications,
    ) -> Option<JobId> {
        // Step 1: shutdown admission precedes all server fact sampling.
        let permit = admit_launch(
            self.process_io
                .jobs(),
        )?;
        // Step 2: resolve what the child runs; the facts stay borrowed until fork has copied them.
        let facts = job_launch::snapshot(server, &spec);
        let input = JobLaunch {
            shell: ShellCommand {
                command: spec.command,
                shell: &facts.shell,
                cwd: spec.cwd,
                home: facts
                    .home
                    .as_ref()
                    .map(|home| home.as_slice()),
                environment: &facts.environment,
                set_shell: spec
                    .flags
                    .contains(JobFlags::DEFAULTSHELL),
            },
            flags: spec.flags,
            size: Winsize {
                ws_row: spec
                    .size
                    .height as u16,
                ws_col: spec
                    .size
                    .width as u16,
                ws_xpixel: 0,
                ws_ypixel: 0,
            },
        };
        self.process_io
            .launch_job(permit, input, notifications)
    }
}

#[cfg(test)]
mod tests {
    use soma_test_harness::local_runtime::run_local;

    use super::*;
    use crate::test_fixtures as S;

    /// Given a closing registry, launch admission rejects the request before borrowing snapshot state.
    #[test]
    fn closing_guard_precedes_snapshot_reads() {
        use soma_job::job_registry;
        run_local(|| async {
            let fixture = S::ServerFixture::new();
            let mut io = S::ServerIoFixture::new();
            {
                let mut io = io.io_context();
                job_registry::job_kill_all(
                    io.process_io()
                        .jobs_mut(),
                );
                let globals = fixture
                    .borrow()
                    .mux()
                    .globals();
                let _environment = globals
                    .global_environment()
                    .borrow_mut();
                let _options = globals
                    .global_session_options()
                    .borrow_mut();
                let spec = JobSpec {
                    flags: JobFlags::DEFAULTSHELL,
                    cwd: Some(b"/"),
                    ..JobSpec::new(b"exit 0")
                };
                assert!(
                    io.run_job(fixture.borrow(), spec, JobNotifications::default())
                        .is_none()
                );
            }
        })
        .expect("job runtime");
    }

    mod lifecycle {
        use std::os::fd::{AsFd, OwnedFd, RawFd};

        use bstr::BString;
        use rustix::io::{Errno, read};
        use soma_client::client_flags::ClientFlags;
        use soma_id::model_key::ClientKey;
        use soma_platform::pty::open_pty;
        use soma_runtime::flow::core_flow_state::IoTaskExit;
        use soma_runtime::io_resources::io_resources::IoTaskKind;
        use soma_runtime::io_resources::lifecycle::{QuiesceIntent, ResourceLifecycle};
        use soma_runtime::runtime_startup;
        use soma_tty::client_tty::tty::TtyFlags;
        use soma_tty::client_tty::tty_driver::{TtyDriveOutcome, TtyDriver};
        use soma_tty::driver;
        use soma_tty::term_id::TermId;
        use tokio::task;
        use tokio::task::{Id, LocalSet};
        use tokio::time::{Duration, timeout};

        use crate::client_terminal::create_term;
        use crate::server_borrow::ServerBorrow;
        use crate::test_fixtures as S;

        /// Installs the real descriptor alias through identify, then requests ordinary native startup.
        fn opened_terminal() -> (S::ServerIoFixture, S::ServerFixture, ClientKey, OwnedFd) {
            let fixture = S::ServerFixture::new();
            S::install_non_command_defaults(
                fixture
                    .borrow()
                    .mux()
                    .globals(),
            );
            // Avoid loading the user's configuration when identify publishes this fixture client.
            let key = fixture
                .ui()
                .client_with(b"tty-lifecycle", ClientFlags::EXIT, None);
            let (master, slave) = open_pty(None, None)
                .unwrap()
                .into_parts();
            driver::terminal_modes::set_nonblocking(master.as_fd(), true).unwrap();
            let mut io = S::ServerIoFixture::new();
            io.identify_terminal(&fixture, key, slave);
            let term = create_term(
                fixture.borrow(),
                key,
                b"lifecycle",
                &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
            )
            .unwrap();
            fixture
                .borrow()
                .clients()
                .with_clients_mut(|clients| {
                    let tty = clients
                        .client_mut(key)
                        .unwrap()
                        .tty_mut();
                    tty.install_term(term);
                    tty.insert_flags(TtyFlags::OPENED);
                    tty.request_start();
                });
            assert_eq!(
                io.io_context()
                    .drive_tty(fixture.borrow(), key),
                TtyDriveOutcome::None
            );
            fixture
                .borrow()
                .clients()
                .with_clients(|clients| {
                    let tty = clients
                        .client(key)
                        .unwrap()
                        .tty();
                    let mut context = io.io_context();
                    assert_eq!(
                        context
                            .io()
                            .resources()
                            .lifecycle(
                                tty.native()
                                    .resource()
                                    .unwrap()
                            )
                            .unwrap(),
                        ResourceLifecycle::Active
                    );
                    assert!(
                        tty.flags()
                            .contains(TtyFlags::STARTED)
                    );
                });
            (io, fixture, key, master)
        }

        /// A pending barrier must keep the same descriptor alias, term registration and open state.
        fn assert_retained(server: ServerBorrow<'_>, key: ClientKey, fd: RawFd, term: TermId) {
            assert_eq!(
                server
                    .clients()
                    .tty()
                    .terms_newest_first(),
                [term]
            );
            server
                .clients()
                .with_clients(|clients| {
                    let client = clients
                        .client(key)
                        .unwrap();
                    assert_eq!(client.fd(), Some(fd));
                    assert_eq!(
                        client
                            .tty()
                            .term()
                            .term_id(),
                        Some(term)
                    );
                    assert!(
                        client
                            .tty()
                            .flags()
                            .contains(TtyFlags::OPENED)
                    );
                });
        }

        /// Separates physical task completion from the driver's observation of its join barrier.
        async fn join_terminal_task(io: &mut S::ServerIoFixture, kind: IoTaskKind) -> (Id, IoTaskExit) {
            let mut io = io.io_context();
            let (resources, _, _, tasks) = io.tty_task_parts();
            let (task, exit) = timeout(Duration::from_secs(2), tasks.join_next_with_id())
                .await
                .unwrap()
                .expect("terminal task")
                .expect("terminal task succeeded");
            let metadata = resources
                .task_metadata(task)
                .unwrap();
            assert_eq!(metadata.kind(), kind);
            (task, exit)
        }

        /// C tty.c:523-546 restores before freeing; native joins defer fd/term release and Closed notification.
        #[test]
        fn close_waits_for_restore_retirement_before_releasing_owners() {
            assert_stop_barrier(QuiesceIntent::Close);
        }

        /// C tty.c:453-519 stops without tty_close's term release at 535; native suspension retains fd and term.
        #[test]
        fn suspend_keeps_term_and_fd_after_restore_retirement() {
            assert_stop_barrier(QuiesceIntent::Suspend);
        }

        fn assert_stop_barrier(intent: QuiesceIntent) {
            let runtime = runtime_startup::build_current_thread().unwrap();
            runtime.block_on(LocalSet::new().run_until(async {
                let (mut io, core, key, master) = opened_terminal();
                let clients = core
                    .borrow()
                    .clients();
                let (fd, term, resource, source) = clients.with_clients_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .unwrap();
                    let fd = client
                        .fd()
                        .unwrap();
                    let tty = client.tty_mut();
                    let term = tty
                        .term()
                        .term_id()
                        .unwrap();
                    let resource = tty
                        .native()
                        .resource()
                        .unwrap();
                    let source = tty
                        .native()
                        .source()
                        .unwrap();
                    if intent == QuiesceIntent::Close {
                        tty.request_close(
                            clients.tty_timers(),
                            clients
                                .tty()
                                .tparm_variables(),
                            false,
                            false,
                            true,
                        );
                    } else {
                        tty.stop(
                            clients.tty_timers(),
                            clients
                                .tty()
                                .tparm_variables(),
                            false,
                            false,
                        );
                    }
                    (fd, term, resource, source)
                });

                // Active transport still owes its join, so no restore or final cleanup is admitted.
                assert_eq!(
                    io.io_context()
                        .drive_tty(core.borrow(), key),
                    TtyDriveOutcome::None
                );
                assert_retained(core.borrow(), key, fd, term);
                {
                    let mut context = io.io_context();
                    assert!(
                        context
                            .io()
                            .resources()
                            .has_task(source)
                    );
                }
                let (active, exit) = join_terminal_task(&mut io, IoTaskKind::ChunkedWriter).await;
                assert_eq!(
                    io.io_context()
                        .drive_tty(core.borrow(), key),
                    TtyDriveOutcome::None
                );
                assert_retained(core.borrow(), key, fd, term);
                {
                    let mut io = io.io_context();
                    let io = io.io();
                    io.resources_mut()
                        .observe_task_exit(active, exit)
                        .unwrap();
                }

                // Restore runs with capabilities and the descriptor retained, including after completion.
                assert_eq!(
                    io.io_context()
                        .drive_tty(core.borrow(), key),
                    TtyDriveOutcome::None
                );
                assert_retained(core.borrow(), key, fd, term);
                let (restore, exit) = join_terminal_task(&mut io, IoTaskKind::QuiesceTask).await;
                let restored = timeout(Duration::from_secs(2), async {
                    let mut restored = Vec::new();
                    while restored.len() < b"clear".len() {
                        let mut bytes = [0; 32];
                        match read(master.as_fd(), &mut bytes) {
                            Ok(0) => panic!("restore PTY closed before controls arrived"),
                            Ok(length) => restored.extend_from_slice(&bytes[..length]),
                            Err(Errno::AGAIN) => task::yield_now().await,
                            Err(error) => panic!("restore PTY read: {error}"),
                        }
                    }
                    restored
                })
                .await
                .unwrap();
                assert_eq!(restored, b"clear");
                assert_eq!(
                    io.io_context()
                        .drive_tty(core.borrow(), key),
                    TtyDriveOutcome::None
                );
                assert_retained(core.borrow(), key, fd, term);
                {
                    let mut io = io.io_context();
                    let io = io.io();
                    io.resources_mut()
                        .observe_task_exit(restore, exit)
                        .unwrap();
                }

                let outcome = io
                    .io_context()
                    .drive_tty(core.borrow(), key);
                if intent == QuiesceIntent::Suspend {
                    assert_eq!(outcome, TtyDriveOutcome::Suspended);
                    assert_retained(core.borrow(), key, fd, term);
                    {
                        let mut context = io.io_context();
                        let io = context.io();
                        assert_eq!(
                            io.resources()
                                .lifecycle(resource)
                                .unwrap(),
                            ResourceLifecycle::Suspended
                        );
                    }
                    clients.with_clients(|clients| {
                        let tty = clients
                            .client(key)
                            .unwrap()
                            .tty();
                        assert!(
                            !tty.flags()
                                .contains(TtyFlags::STARTED)
                        );
                        assert!(
                            !tty.native()
                                .is_closed()
                        );
                    });
                    // Closing the suspended terminal must finally retire the retained registration.
                    clients.with_clients_mut(|registry| {
                        let tty = registry
                            .client_mut(key)
                            .unwrap()
                            .tty_mut();
                        tty.request_close(
                            clients.tty_timers(),
                            clients
                                .tty()
                                .tparm_variables(),
                            false,
                            false,
                            true,
                        );
                    });
                    assert_eq!(
                        io.io_context()
                            .drive_tty(core.borrow(), key),
                        TtyDriveOutcome::Closed {
                            notify_peer: true
                        }
                    );
                } else {
                    assert_eq!(
                        outcome,
                        TtyDriveOutcome::Closed {
                            notify_peer: true
                        }
                    );
                }
                {
                    let mut context = io.io_context();
                    let io = context.io();
                    assert_eq!(
                        io.resources()
                            .lifecycle(resource)
                            .unwrap(),
                        ResourceLifecycle::Closed
                    );
                }
                assert!(
                    clients
                        .tty()
                        .terms_newest_first()
                        .is_empty()
                );
                clients.with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(key)
                        .unwrap();
                    assert_eq!(client.fd(), None);
                    assert!(
                        !client
                            .tty()
                            .has_term()
                    );
                    assert!(
                        !client
                            .tty()
                            .flags()
                            .contains(TtyFlags::OPENED)
                    );
                    assert!(!TtyDriver::take_close_notification(client.tty_mut()));
                });
                assert_eq!(
                    io.io_context()
                        .drive_tty(core.borrow(), key),
                    TtyDriveOutcome::None,
                    "Closed notification replayed"
                );
                assert_eq!(read(master.as_fd(), &mut [0; 1]), Err(Errno::IO), "PTY slave root remained open");
            }));
        }
    }

    #[test]
    fn failed_driver_start_clears_pending_requests() {
        use std::fs::File;
        use std::rc::Rc;

        use soma_runtime::flow::transport_progress::TransportProgress;
        use soma_runtime::io_resources::io_resources::UnregisteredResource;
        use soma_runtime::io_resources::lifecycle::QuiesceIntent;
        use soma_runtime::runtime_startup;
        use soma_tty::client_tty::tty::TtyFlags;
        use soma_tty::client_tty::tty_command_context::TtyOutputCommand;
        use soma_tty::client_tty::tty_driver::{TtyDriveOutcome, TtyDriver};
        use soma_tty::client_tty::tty_native::TtyNativeLifecycle;

        let runtime = runtime_startup::build_current_thread().expect("driver runtime");
        let _entered = runtime.enter();
        let fixture = S::ServerFixture::new();
        let key = fixture
            .ui()
            .client(b"failed-start");
        let mut io = S::ServerIoFixture::new();
        let source = {
            let mut context = io.io_context();
            let resources = context
                .io()
                .resources_mut();
            let resource = resources
                .try_register(UnregisteredResource::fd(
                    File::open("/dev/null")
                        .unwrap()
                        .into(),
                ))
                .unwrap();
            resources
                .source(resource)
                .unwrap()
        };
        fixture
            .borrow()
            .clients()
            .with_clients_mut(|clients| {
                let tty = clients
                    .client_mut(key)
                    .expect("registered client")
                    .tty_mut();
                tty.native_mut()
                    .register(source, Rc::new(TransportProgress::default()));
                tty.remove_flags(tty.flags());
                tty.insert_flags(TtyFlags::OPENED);
                tty.request_start();
            });
        fixture
            .borrow()
            .clients()
            .output()
            .send(key, TtyOutputCommand::SendRequests(0));
        assert!(
            fixture
                .borrow()
                .clients()
                .with_clients(|clients| clients
                    .client(key)
                    .unwrap()
                    .tty()
                    .pending_requests())
        );
        assert_eq!(
            io.io_context()
                .drive_tty(fixture.borrow(), key),
            TtyDriveOutcome::None
        );
        fixture
            .borrow()
            .clients()
            .with_clients(|clients| {
                let tty = clients
                    .client(key)
                    .expect("registered client")
                    .tty();
                assert!(!tty.pending_requests());
                assert_eq!(TtyDriver::state(tty).0, TtyNativeLifecycle::Idle);
                assert_eq!(
                    tty.native()
                        .stop_intent(),
                    Some(QuiesceIntent::Close)
                );
            });
    }
}
