#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener as StdUnixListener;
use std::{io, process, time as std_time};

use jiff::Timestamp;
use rustix::io as rustix_io;
use rustix::process::Signal;
use soma_child::child_signal;
use soma_child::child_signal::ChildSignal;
use soma_child::exec_signal_state::proc_clear_signals;
use soma_child::wait_status::{WaitStatus, reap_child};
use soma_client::client_flags::ClientFlags;
use soma_client::lifecycle::create_client_from_fd;
use soma_config::options::option_owner::OptionOwner;
use soma_config::widths::update_widths;
use soma_control::control_clients::ControlClients;
use soma_emulator::keys::input_key_build;
use soma_error::error;
use soma_error::error::{Error, Message, ServerError};
use soma_events::events::Events;
use soma_handlers::key::bind::key_bindings_init;
use soma_id::model_key::ClientKey;
use soma_interaction::spawn;
use soma_log::logger::log_get_level;
use soma_mux::window::pane_stream_facts::PaneStreamFacts;
use soma_platform::stdio::write_stderr;
use soma_proc::process::{DaemonFork, Process, proc_fork_and_daemon};
use soma_resource_probe::recorder::imp;
use soma_runtime::bootstrap_signals::BootstrapSignals;
use soma_server::acl::server_acl::ServerAcl;
use soma_server::server_actions::ServerActions;
use soma_server::server_borrow::ServerBorrow;
use soma_server::server_children::ServerChildren;
use soma_server::server_socket::ServerSocket;
use soma_server::{client_lifecycle, pane_editor, pane_wait, server_io};
use soma_tmux_ipc::message_type;
use soma_tmux_transport::listener::{SocketAccess, create_listener};
use soma_tmux_transport::listener_session::ListenerSession;
use soma_tty::client_tty::tty_client::tty_create_log;
use soma_ui::prompt::history_view::PromptHistoryView;
#[cfg(feature = "usdt-probes")]
use soma_usdt::trace;
use tokio::{task, time};

use crate::core::CoreState;
use crate::core_owner::CoreOwner;
use crate::driver::{IoState, RoleDriver, run_role};
use crate::phases::PEER;
use crate::resource_census;
#[cfg(feature = "usdt-probes")]
use crate::role;
use crate::role::client::server_lock::ServerLock;
use crate::role::server_turn::ServerTurn;

/// The server's listening socket while it accepts; replacing or cancelling the session closes the old socket.
struct ServerListenerState {
    active: Option<ListenerSession>,
}

impl ServerListenerState {
    /// Starts without a listening socket.
    fn empty() -> Self {
        Self {
            active: None,
        }
    }

    /// Starts accepting on `listener` in the peer phase, replacing (and closing) any earlier socket.
    /// Registering the socket with the reactor cannot fail upstream, so failure here is fatal.
    fn install(&mut self, listener: StdUnixListener, driver: &RoleDriver) {
        if let Err(error) = listener.set_nonblocking(/* nonblocking */ true) {
            soma_log::fatal!(fatal_io_error(error), "set listener nonblocking");
        }

        let root = driver.root();
        let mux = root.mux_borrow();
        let io = mux
            .streams()
            .io();
        let listener = io
            .open_listener(listener.into())
            .unwrap_or_else(|error| soma_log::fatal!(fatal_io_error(error), "register server listener"));

        let session = ListenerSession::start(
            listener,
            driver
                .root()
                .spawner(),
            PEER,
        );

        self.active = Some(session);
    }

    /// Applies a requested socket rebuild, then creates a client for the connection the session accepted this turn.
    /// Implements the core-side part of upstream `server_accept()`: a connection arriving during exit is closed,
    /// and a denied client receives an exit message. Rebuild failure leaves the old listener active; an accept
    /// error outside upstream's retry classes is fatal. No registry borrow crosses client creation.
    fn drive(&mut self, core: &CoreState, driver: &mut RoleDriver) {
        let server = core.server_borrow();
        self.rebuild_if_requested(server, driver);
        let Some(session) = self
            .active
            .as_ref()
        else {
            return;
        };
        if let Some(error) = session.failure() {
            soma_log::fatal!(fatal_io_error(error), "server listener accept failed");
        }
        let Some(connection) = session.take() else {
            return;
        };
        if server
            .state()
            .exit_requested()
            .get()
        {
            return;
        }
        let client_key = client_lifecycle::create(server, connection, driver.peers_mut());
        let client_pack = core.client_borrow();
        client_pack.with_clients_mut(|clients| {
            let client = clients
                .client_mut(client_key)
                .expect("new client disappeared");
            if !ServerAcl::new(server.state(), client_pack.clients()).join(client) {
                client.set_exit_status(1);
                let error = Error::from(ServerError::AclAccessDenied);
                client.exit_with_message(
                    error
                        .message()
                        .into(),
                );
            }
        });
    }

    /// Consumes a pending socket rebuild request; on failure the old listener stays active.
    fn rebuild_if_requested(&mut self, server: ServerBorrow<'_>, driver: &mut RoleDriver) {
        let rebuild_requested = server
            .state()
            .listener_rebuild_requested()
            .replace(false);
        if !rebuild_requested {
            return;
        }
        let flags = server
            .state()
            .client_flags()
            .get();
        let server_socket = ServerSocket::new(
            server.state(),
            server
                .mux()
                .mux(),
            server.socket_path(),
        );
        // Bound first: the path borrow must end before `update` reads the path again.
        let created = create_server_socket(
            &server
                .socket_path()
                .borrow(),
            flags,
        );
        if let Ok(listener) = created {
            self.install(listener, driver);
            server_socket.update();
        }
    }

    /// Stops admission: the listening socket and any connection not yet taken close here.
    fn cancel(&mut self) {
        self.active = None;
    }
}

/// Starts the server before the client runtime exists, transferring the child-side startup resources.
/// Port of `server_start()`; bootstrap signals must remain blocked through daemonization.
/// The fork parent receives its owned startup socket and unchanged root. The daemon child, or
/// `NO_FORK` process, clears bootstrap dispositions and runs the server role to process exit.
pub(crate) fn server_start(
    core: CoreOwner,
    flags: ClientFlags,
    lock: Option<ServerLock>,
    signals: BootstrapSignals,
) -> (OwnedFd, CoreOwner) {
    let mut fd = None;
    if !flags.intersects(ClientFlags::NO_FORK) {
        // SAFETY: no role runtime exists and bootstrap blocks signals; each fork branch owns its resources.
        let fork_result = unsafe { proc_fork_and_daemon() };
        match fork_result {
            DaemonFork::Parent(descriptor) => return (descriptor, core),
            DaemonFork::Child(descriptor) => fd = Some(descriptor),
        }
    }
    proc_clear_signals(false);
    if let Err(error) = run_role(|| server_role_main(core, fd, flags, lock, signals)) {
        soma_log::fatal!(fatal_io_error(error), "creating Tokio server runtime failed");
    }
    process::exit(0);
}

/// Makes a client of a connected socket the way the server adopts its starting client's (`server_start()` handing
/// the fork's socket to `server_client_create()`), with the server's presentation setup; tests connect clients the same way.
pub(crate) fn adopt_client_socket(core: &CoreState, driver: &mut RoleDriver, fd: OwnedFd) -> ClientKey {
    let key = create_client_from_fd(core.client_borrow(), fd, driver.peers_mut());
    client_lifecycle::initialize_view(core.server_borrow(), key);
    key
}

/// Port of `server_create_socket()`'s policy around the transport's socket: the default socket admits the owner's
/// group, and every failure names the raw path bytes, as C prints them.
fn create_server_socket(path: &[u8], flags: ClientFlags) -> error::Result<StdUnixListener> {
    let access = if flags.contains(ClientFlags::DEFAULT_SOCKET) {
        SocketAccess::OwnerAndGroup
    } else {
        SocketAccess::Owner
    };
    create_listener(path, access).map_err(|source| {
        Error::from(ServerError::SocketCreate {
            path: path
                .to_vec()
                .into(),
            source,
        })
    })
}

/// Preserves an OS error code for fatal diagnostics, or substitutes the historical `EINVAL` fallback.
fn fatal_io_error(error: io::Error) -> io::Error {
    // Server fatal messages historically map failures without an OS code to EINVAL.
    if error
        .raw_os_error()
        .is_some()
    {
        error
    } else {
        io::Error::from(rustix_io::Errno::INVAL)
    }
}

/// Tidies jobs and rearms the next maintenance deadline. C also calls `malloc_trim(0)` here; Soma does not (DIFF.md).
/// Port of `server_tidy_event()`; runs synchronously against the live server root.
pub(crate) fn server_handle_tidy_due(core: &CoreState) {
    ServerActions::new(core.server_borrow()).tidy();
}

/// Owns the post-bootstrap server lifetime inside the role runtime.
/// Initializes signals and the reaper before restoring the original mask, then builds domain state,
/// installs the listener and startup client, and releases the startup lock. Socket-creation failure
/// is reported to that client or stderr; driver failures are fatal. After the role loop, cancels
/// admission, closes pending owners and deferred frees, flushes peers, saves history and joins tasks
/// before dropping the driver and final shared root. Continues the child path of `server_start()`.
async fn server_role_main(
    core: CoreOwner,
    fd: Option<OwnedFd>,
    flags: ClientFlags,
    lock: Option<ServerLock>,
    signals: BootstrapSignals,
) {
    // Step 1: install process/signal state before restoring the bootstrap mask.
    let root = core.shared_state();
    let core_state = &*root;
    #[cfg(feature = "usdt-probes")]
    trace::runtime_start(|| role::ROLE_SERVER);
    let mut driver = match RoleDriver::start(core) {
        Ok(driver) => driver,
        Err(error) => soma_log::fatal!(fatal_io_error(error), "starting Tokio server backend failed"),
    };
    let server = core_state.server_borrow();
    server
        .state()
        .client_flags()
        .set(flags);
    let socket_path = server.socket_path();
    let socket_path = socket_path
        .borrow()
        .clone();
    driver.install_process(
        Process::start(&socket_path, b"server", signals.original(), message_type::PROTOCOL_VERSION),
        server_signal,
    );
    server_signal(core_state, Signal::CHILD.as_raw(), driver.io_state());
    if let Err(error) = signals.restore() {
        soma_log::fatal!(fatal_io_error(error), "restoring Tokio server signals failed");
    }
    #[cfg(feature = "usdt-probes")]
    trace::runtime_ready(|| role::ROLE_SERVER);
    // Step 2: initialize domain defaults before listener admission and startup-client publication.
    initialize_server_state(core_state);
    let mut listener = start_server_listener(core_state, &mut driver, fd, flags, lock);

    // Step 3: listener admission precedes each synchronous server turn.
    ServerActions::new(server).arm_tidy();
    ServerAcl::new(
        server.state(),
        core_state
            .client_borrow()
            .clients(),
    )
    .init();
    if let Err(error) = driver
        .run_process(|driver| {
            listener.drive(core_state, driver);

            i32::from(ServerTurn::run(core_state, driver))
        })
        .await
    {
        soma_log::fatal!(fatal_io_error(error), "Tokio server role loop failed");
    }
    // Step 4: stop admission, close owners, flush peers and join tasks before dropping either root hold.
    listener.cancel();
    shutdown_server(core_state, &mut driver).await;
    drop(driver);
    drop(root);
    imp::record_shutdown_completed(resource_census::after_owners);
    #[cfg(feature = "usdt-probes")]
    trace::runtime_stop();
    #[cfg(feature = "usdt-probes")]
    trace::runtime_stopped();
}

/// Port of `server_start()`'s pre-listener state initialization, preserving table/index/event order.
fn initialize_server_state(core_state: &CoreState) {
    if log_get_level() > 1 {
        tty_create_log(
            core_state
                .client_borrow()
                .tty(),
        );
    }
    input_key_build(
        core_state
            .format_borrow()
            .characters(),
    );
    let mux = core_state.mux_borrow();
    let globals = mux.globals();
    update_widths(
        mux.widths(),
        &globals
            .global_options()
            .borrow(),
    );
    mux.with_registry_mut(|registry| registry.clear_window_index());
    mux.with_registry_mut(|registry| registry.clear_pane_index());
    mux.with_registry_mut(|registry| registry.clear_session_indices());
    key_bindings_init(core_state.command_borrow());
    ControlClients::new(core_state.control_borrow()).build_events();
    Events::new(
        core_state
            .events_borrow()
            .dispatch(),
    )
    .build_hooks();
    core_state.set_start_time(Timestamp::now());
}

/// Opens listener admission, creates the inherited client, then releases the startup lock before diagnostics.
/// # Panics
/// A forked server must receive its startup client descriptor.
fn start_server_listener(
    core_state: &CoreState,
    driver: &mut RoleDriver,
    fd: Option<OwnedFd>,
    flags: ClientFlags,
    lock: Option<ServerLock>,
) -> ServerListenerState {
    let mut listener = ServerListenerState::empty();
    let server = core_state.server_borrow();
    let server_socket = ServerSocket::new(
        server.state(),
        core_state
            .mux_borrow()
            .mux(),
        server.socket_path(),
    );
    // Bound first: the path borrow must end before `update` reads the path again.
    let created = create_server_socket(
        &server
            .socket_path()
            .borrow(),
        flags,
    );
    let socket_error = match created {
        Ok(socket) => {
            listener.install(socket, driver);
            server_socket.update();
            None
        }
        Err(cause) => Some(cause),
    };
    let client_key = if !flags.intersects(ClientFlags::NO_FORK) {
        Some(adopt_client_socket(core_state, driver, fd.expect("forked server has no client descriptor")))
    } else {
        let globals = core_state
            .mux_borrow()
            .globals();
        globals
            .global_options()
            .borrow_mut()
            .set_number(b"exit-empty", 0);
        None
    };
    if let Some(lock) = lock {
        lock.release();
    }
    if let Some(cause) = socket_error {
        let message = cause.message();
        if let Some(key) = client_key {
            core_state
                .client_borrow()
                .with_clients_mut(|clients| {
                    let client = clients
                        .client_mut(key)
                        .expect("new client disappeared");
                    client.set_exit_status(1);
                    client.exit_with_message(message.into());
                });
        } else {
            write_stderr(&[&message, b"\n"]);
            process::exit(1);
        }
    }

    listener
}

/// Drains server owners and deferred frees before peer flush, history save and final task joins.
/// Runs after listener cancellation; failures keep their existing fatal diagnostics and deadline.
async fn shutdown_server(core_state: &CoreState, driver: &mut RoleDriver) {
    if let Err(error) = driver
        .close_pending_owners()
        .await
    {
        soma_log::fatal!(fatal_io_error(error), "closing server file and format owners failed");
    }
    let deferred_deadline = time::Instant::now() + std_time::Duration::from_secs(5);
    while driver.has_deferred_frees() {
        driver.dispatch_deferred_frees();
        if time::Instant::now() >= deferred_deadline {
            soma_log::fatal!(
                io::Error::last_os_error(),
                "server deferred frees did not close before shutdown deadline"
            );
        }
        task::yield_now().await;
    }
    if let Err(error) = driver
        .shutdown_peers()
        .await
    {
        soma_log::fatal!(fatal_io_error(error), "flushing Tokio server role failed");
    }
    let history_file = core_state
        .options(OptionOwner::Global)
        .string(b"history-file");
    PromptHistoryView::new(
        core_state
            .ui_borrow()
            .history(),
    )
    .save(&history_file, || {
        let home = core_state
            .client_borrow()
            .home();
        home.get()
    });
    driver.shutdown();
}
/// Handles a standard signal delivered by the driver, not from an OS signal-handler context.
/// Port of `server_signal()`: TERM/INT request shutdown, CHLD drains child statuses, USR1 requests
/// listener rebuild on a later turn, and each USR2 delivery toggles process logging.
fn server_signal(core: &CoreState, signal: i32, io_state: &mut IoState) {
    use crate::role::signal as role_signal;

    let signal = Signal::from_named_raw(signal).expect("driver delivers standard signals");
    soma_log::log_debug!("server_signal: {}", role_signal::name(signal));
    let server = core.server_borrow();
    match signal {
        Signal::INT | Signal::TERM => {
            let state = server.state();
            state
                .exit_requested()
                .set(true);
            ServerActions::new(server).send_exit();
        }
        Signal::CHILD => {
            server_child_signal(core, &mut io_state.context());
        }
        Signal::USR1 => {
            let state = server.state();
            state
                .listener_rebuild_requested()
                .set(true);
        }
        Signal::USR2 => {
            io_state
                .process()
                .toggle_log();
        }
        _ => {}
    };
}
/// Drains available stop and exit statuses for any child without blocking, including unregistered children.
/// Port of `server_child_signal()` and the server's single reap path: SIGCHLD is only its wakeup.
/// Stops are dispatched separately from exits; no ready child or `ECHILD` ends the sweep, and
/// other wait errors are fatal. Reaping does not itself close the corresponding PTY or job stream.
fn server_child_signal(core: &CoreState, io: &mut server_io::ServerIo<'_>) {
    loop {
        let (pid, status) = match reap_child() {
            Ok(Some(child)) => child,
            Ok(None) => return,
            Err(error) => soma_log::fatal!(error, "waitpid failed"),
        };
        if status
            .stop_signal()
            .is_some()
        {
            server_child_stopped(core, pid, status, io);
        } else if status.has_ended() {
            server_child_exited(core, pid, status);
        }
    }
}
/// Applies a reaped PID's raw wait status to matching panes before completing the child's resource-table wait.
/// Port of `server_child_exited()`: records exit flags, finishes pane wait/editor work, then destroys
/// panes only when their lifecycle is ready. PID matching does not transfer descriptor ownership.
fn server_child_exited(core: &CoreState, pid: u32, status: WaitStatus) {
    let mux = core.mux_borrow();
    let panes = mux.with_registry_and_pane_process(|registry, processes| {
        ServerChildren::new(registry, processes).panes(pid, true)
    });
    for key in panes {
        let id = mux.with_registry_and_pane_process_mut(|registry, processes| {
            let pane = registry
                .pane_mut(key)
                .expect("exited pane disappeared");
            let process = processes
                .processes_mut()
                .get_mut(key)
                .expect("exited pane process disappeared");
            process.record_exit_status(status.raw());
            pane.mark_exit_status_ready();
            pane.id()
        });
        soma_log::log_debug!("%{} exited", id.get());
        pane_wait::finish_wait(core.server_borrow(), key);
        if let Some(delivery) = pane_editor::finish_editor(core.server_borrow(), key) {
            spawn::editor::deliver_editor(core.command_borrow(), delivery);
        }
        let awaits_status = pane_wait::awaits_exit_status(core.server_borrow(), key);
        if mux.with_registry_and_pane_process(|registry, processes| {
            let record = processes
                .get(key)
                .expect("exited pane process disappeared");
            let pane = registry
                .pane(key)
                .expect("exited pane disappeared");
            pane.is_destroy_ready(
                PaneStreamFacts::for_destroy_check(
                    pane.id()
                        .get(),
                    record.io(),
                ),
                awaits_status,
            )
        }) {
            ServerActions::new(core.server_borrow()).destroy_pane(key, true);
        }
    }
    mux.streams()
        .io()
        .complete_wait(pid, status.raw());
}
/// Handles a stopped child's wait status without marking it exited or reaped.
/// Port of `server_child_stopped()`: TTIN/TTOU stops are ignored; other matching pane groups receive
/// CONT with a PID fallback on failure, then the job registry handles the same stop without completing a wait.
fn server_child_stopped(core: &CoreState, pid: u32, status: WaitStatus, io: &mut server_io::ServerIo<'_>) {
    if status.is_terminal_stop() {
        return;
    }
    let panes = core
        .mux_borrow()
        .with_registry_and_pane_process(|registry, processes| {
            ServerChildren::new(registry, processes).panes(pid, false)
        });
    for _ in panes {
        if child_signal::signal_child_group(pid, ChildSignal::Continue).is_err() {
            let _ = child_signal::signal_child(pid, ChildSignal::Continue);
        }
    }
    io.with_jobs(|jobs| jobs.child_stopped(pid, status));
}

#[cfg(test)]
pub(crate) mod tests {
    mod command_drain {
        use std::cell::Cell;
        use std::rc::Rc;
        use std::time::Duration;

        use tokio::time;

        use crate::core::test_support;
        use crate::driver::{RoleDriver, run_role};
        use crate::role::server_turn::ServerTurn;
        use crate::test_fixtures;

        #[test]
        fn a_timer_woken_command_resumes_in_the_second_queue_drain() {
            run_role(|| async {
                let owner = test_support::test_core();
                let root = owner.shared_state();
                test_fixtures::initialize_options(root.mux_borrow());
                let globals = root
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_number(b"exit-empty", 0);
                let mut driver = RoleDriver::start(owner).unwrap();
                // The task shares only its progress counter with the test.
                let steps = Rc::new(Cell::new(0));
                let observed = Rc::clone(&steps);
                let tasks = root
                    .command_borrow()
                    .command_state()
                    .tasks();
                tasks.spawn_detached(|cx| {
                    Box::pin(async move {
                        let (timer, observed) = cx
                            .step(move |command, _| {
                                observed.set(1);
                                let timers = command.command_timers();
                                (timers.sleep(timers.new_order(), timers.now()), observed)
                            })
                            .await;
                        timer.await;
                        cx.step(move |_, _| observed.set(2))
                            .await;
                        Ok(())
                    })
                });

                root.server_io()
                    .request_core_turn();
                time::timeout(Duration::from_secs(2), driver.process_turn())
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(steps.get(), 0, "the process turn must not poll command work");
                assert!(!ServerTurn::run(&root, &mut driver));
                assert_eq!(root.next_timer_due(), None, "the command timer was not dispatched");
                assert_eq!(steps.get(), 2, "the second queue drain must resume timer-woken work");

                root.server_io()
                    .request_core_turn();
                time::timeout(Duration::from_secs(2), driver.process_turn())
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(steps.get(), 2, "a finished task must not run again");
                assert!(!ServerTurn::run(&root, &mut driver));
                assert_eq!(steps.get(), 2);
                driver.shutdown();
            })
            .unwrap();
        }
    }

    mod creation {
        use crate::test_fixtures::connect_client;

        /// Given an inherited blocking socket, when registered, then it becomes nonblocking and owns a client pin.
        #[test]
        fn inherited_socket_becomes_a_nonblocking_client_peer() {
            use std::os::unix::net;

            use rustix::fs;
            use soma_config::options;
            use soma_runtime::runtime_startup;

            use crate::core::test_support;
            use crate::driver;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = test_support::test_core();
            let core = owner.shared_state();
            let definition = options::option_def::OptionDef::find(b"extended-keys").unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(definition, None);
            let mut driver = driver::RoleDriver::start(owner).unwrap();
            let (stream, _peer) = net::UnixStream::pair().unwrap();
            let observed = stream
                .try_clone()
                .unwrap();
            assert!(
                !fs::fcntl_getfl(&observed)
                    .unwrap()
                    .contains(fs::OFlags::NONBLOCK)
            );
            // When
            let key = connect_client(&core, &mut driver, stream.into());
            // Then
            assert!(
                fs::fcntl_getfl(&observed)
                    .unwrap()
                    .contains(fs::OFlags::NONBLOCK)
            );
            assert_eq!(
                core.client_borrow()
                    .with_clients(|clients| clients.client_pins(key)),
                Some(1)
            );
            assert!(
                core.client_borrow()
                    .with_clients(|clients| {
                        clients
                            .client(key)
                            .is_some()
                    })
            );
        }
    }

    mod teardown_order {
        use std::future::Future;
        use std::pin::Pin;
        use std::task::{Context, Poll, Waker};

        use soma_child::wait_status::WaitStatus;
        use soma_command::queue::executor::Executor;
        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::option_owner::OptionOwner;
        use soma_id::model_key::ClientKey;
        use soma_id::queue_item::QueueItemId;
        use soma_interaction::continuations;
        use soma_interaction::prompt::dispatch;
        use soma_mux::window::pane_stream_facts::PaneStreamFacts;
        use soma_server::pane_wait;
        use soma_server::server_borrow::ServerBorrow;
        use soma_turn::completion::{self, Completer};

        use crate::core::CoreState;

        /// These scenes use queue tasks, never production command handlers.
        static WAITING: Executor = Executor::new(
            |id, _, _| panic!("the teardown test table binds no handler for {id:?}"),
            continuations::dispatch,
            dispatch::deliver,
        );

        /// Parks a stand-in independently of the pane's exit source observed by the test.
        fn waiting_command(core: &CoreState, client: Option<ClientKey>) -> (QueueItemId, Completer<()>) {
            let command = core.command_borrow();
            let (release, receive) = completion::completion();
            let item = command
                .command_state()
                .tasks()
                .append(command, client, b"test-wait", |_, _| {
                    Box::pin(async move {
                        let _ = receive.await;

                        Ok(())
                    })
                });

            (item, release)
        }

        fn record(server: ServerBorrow<'_>, message: &str) {
            let line = format!("{message}\n");
            let options = server
                .mux()
                .globals()
                .global_options();
            options
                .borrow_mut()
                .set_string(b"@trace", line.as_bytes(), true);
        }

        fn trace(core: &CoreState) -> Vec<String> {
            let bytes = core
                .option_views()
                .at(OptionOwner::Global)
                .string(b"@trace");
            let text = String::from_utf8(bytes.to_vec()).unwrap();
            text.lines()
                .map(str::to_owned)
                .collect()
        }

        /// Given PTY EOF with a status waiter, when the real reap entry later runs,
        /// then missing status first blocks destruction and reap completes wait before the full server policy.
        #[test]
        fn eof_first_status_waiter_is_completed_by_later_reap_before_exit_notification() {
            use std::os::unix::net;

            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_handlers::pane_lifecycle;
            use soma_id::queue_item::QueueItemId;
            use soma_mux::window::flags::PaneFlags;
            use soma_mux::window::panes::Panes;
            use soma_queue::queue_owner::QueueOwner;
            use soma_server::event_dispatch::{self, SinkExecutor};
            use soma_server::pane_endpoint;

            use crate::core::test_support::tables_core;
            use crate::driver::{RoleDriver, run_role};
            use crate::role::server::server_child_exited;
            use crate::test_fixtures as app_test_support;

            fn observe(server: ServerBorrow<'_>, notification: &Notification, wait: QueueItemId) {
                let key = notification
                    .data()
                    .pane_key(b"pane")
                    .unwrap();
                let is_pane_waiting = server
                    .state()
                    .pane_waits()
                    .is_waiting(key);
                assert!(!is_pane_waiting, "the reap finishes {wait:?}'s pane wait before the notice");
                server
                    .mux()
                    .with_registry_and_pane_process(|registry, processes| {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        let record = processes
                            .get(key)
                            .unwrap();
                        assert_eq!(
                            record
                                .process()
                                .exit_status(),
                            31 << 8
                        );
                        assert!(
                            pane.flags()
                                .contains(PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN)
                        );
                        assert!(
                            record
                                .io()
                                .pty()
                                .is_none()
                        );
                    });
                record(server, "PaneDied observes resumed waiter");
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                event_dispatch::hook_event,
                event_dispatch::hook_monitor,
                observe,
            );
            run_role(|| async {
                // Given
                let owner = tables_core(&WAITING, &SINKS);
                let core = owner.shared_state();
                let clients = core.client_borrow();
                let mux = core.mux_borrow();
                // Reading an unset user option is fatal, so the trace starts empty.
                mux.globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@trace", b"", false);
                let (_, key, _) = app_test_support::split_window(&core, 81, 24);
                let (pty, mut peer) = net::UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                mux.with_pane_process_mut(key, |record| {
                    record
                        .process_mut()
                        .set_pid(Some(4242))
                })
                .unwrap();
                mux.with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    pane.options_mut()
                        .set_number(b"remain-on-exit", 1);
                    pane.options_mut()
                        .set_string(b"remain-on-exit-format", b"", false);
                    processes
                        .streams_mut()
                        .get_mut(key)
                        .unwrap()
                        .install_pty(
                            app_test_support::open_stream(&core, pty.into()),
                            mux.streams()
                                .gates(),
                        );
                });
                let mut driver = RoleDriver::start(owner).unwrap();
                let (wait, release) = waiting_command(&core, None);
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                let mut exited = core
                    .server_borrow()
                    .state()
                    .pane_waits()
                    .set(key, Some(wait))
                    .expect("an item installs an exit source");
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(b"pane-died", SinkKind::WaitFor(wait));

                // When: deliver the session's terminal callback; real EOF servicing is pinned in panes tests.
                pane_endpoint::pane_terminal(core.server_borrow(), key);
                mux.with_registry_and_pane_process(|registry, processes| {
                    let pane = registry
                        .pane(key)
                        .unwrap();
                    assert!(
                        pane.flags()
                            .contains(PaneFlags::EXITED)
                    );
                    assert!(
                        !pane
                            .flags()
                            .contains(PaneFlags::STATUSREADY)
                    );
                    assert!(
                        !pane.is_destroy_ready(
                            PaneStreamFacts::for_destroy_check(
                                pane.id()
                                    .get(),
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io(),
                            ),
                            true
                        )
                    );
                });
                assert!(pane_wait::awaits_exit_status(core.server_borrow(), key));
                pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
                assert!(
                    mux.with_pane_process(key, |record| {
                        record
                            .io()
                            .has_live_pty()
                    })
                    .unwrap()
                );
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Global),
                    None
                );
                assert!(trace(&core).is_empty());
                record(core.server_borrow(), "EOF without status leaves waiter and stream retained");
                server_child_exited(&core, 4242, WaitStatus::from_raw(31 << 8));

                // Then
                assert_eq!(
                    Pin::new(&mut exited).poll(&mut Context::from_waker(Waker::noop())),
                    Poll::Ready(Some(())),
                    "the later reap finishes the pane wait"
                );
                assert!(Panes::new(mux).respawn_needs_close(key));
                record(core.server_borrow(), "later reap resumes waiter and queues ServerDestroy");
                pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
                use std::io::Read;
                assert_eq!(
                    peer.read(&mut [0])
                        .unwrap(),
                    0
                );
                record(core.server_borrow(), "physical EOF after policy");
                assert_eq!(
                    trace(&core),
                    [
                        "EOF without status leaves waiter and stream retained",
                        "later reap resumes waiter and queues ServerDestroy",
                        "PaneDied observes resumed waiter",
                        "physical EOF after policy"
                    ]
                );
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
                assert!(!release.is_abandoned());
                release.complete(());
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                driver.shutdown();
            })
            .unwrap();
        }

        /// Given repeated pane PIDs and waiting clients, when a reap precedes PTY teardown,
        /// then only indexed first matches receive raw status and wait completion before deferred exit notifications.
        #[test]
        fn reap_first_records_first_matches_and_finishes_wait_before_queued_server_destroy_notifies() {
            use soma_client::exit_reply::ExitReply;
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_handlers::pane_lifecycle;
            use soma_id::queue_item::QueueItemId;
            use soma_id::resolved_target::ResolvedTarget;
            use soma_mux::window::flags::PaneFlags;
            use soma_mux::window::panes::Panes;
            use soma_queue::queue_owner::QueueOwner;
            use soma_server::event_dispatch::{self, SinkExecutor};
            use soma_server::server_children::ServerChildren;

            use crate::core::test_support::tables_core;
            use crate::driver::{RoleDriver, run_role};
            use crate::role::server::server_child_exited;
            use crate::test_fixtures as app_test_support;
            use crate::test_fixtures::clients::register_test_client;

            fn observe(server: ServerBorrow<'_>, notification: &Notification, wait: QueueItemId) {
                let key = notification
                    .data()
                    .pane_key(b"pane")
                    .unwrap();
                let queue = server
                    .clients()
                    .queue();
                let (pane, client) = queue.with_item(wait, |item| {
                    (
                        item.state()
                            .current_target()
                            .pane,
                        item.client(),
                    )
                });
                if pane != Some(key) {
                    return;
                }
                let client = client.unwrap();
                let is_pane_waiting = server
                    .state()
                    .pane_waits()
                    .is_waiting(key);
                assert!(!is_pane_waiting, "the exit finishes {client:?}'s pane wait before the notice");
                server
                    .mux()
                    .with_registry_and_pane_process(|registry, processes| {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        let process = processes
                            .get(key)
                            .unwrap();
                        assert_eq!(
                            process
                                .process()
                                .exit_status(),
                            23 << 8
                        );
                        assert!(
                            pane.flags()
                                .contains(PaneFlags::EXITED | PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN)
                        );
                        assert!(
                            process
                                .io()
                                .pty()
                                .is_none()
                        );
                    });
                record(server, "PaneDied observes completed wait and raw status");
            }
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                event_dispatch::hook_event,
                event_dispatch::hook_monitor,
                observe,
            );
            run_role(|| async {
                // Given
                let owner = tables_core(&WAITING, &SINKS);
                let core = owner.shared_state();
                let clients = core.client_borrow();
                let mux = core.mux_borrow();
                // Reading an unset user option is fatal, so the trace starts empty.
                mux.globals()
                    .global_options()
                    .borrow_mut()
                    .set_string(b"@trace", b"", false);
                let mut selected = Vec::new();
                let mut ignored = Vec::new();
                let scenes = [
                    app_test_support::split_window(&core, 81, 24),
                    app_test_support::split_window(&core, 81, 24),
                ];
                for (_, first, second) in scenes
                    .into_iter()
                    .rev()
                {
                    mux.with_registry_and_pane_process_mut(|registry, processes| {
                        for key in [first, second] {
                            let pane = registry
                                .pane_mut(key)
                                .unwrap();
                            processes
                                .processes_mut()
                                .get_mut(key)
                                .unwrap()
                                .set_pid(Some(4242));
                            pane.options_mut()
                                .set_number(b"remain-on-exit", 1);
                            pane.options_mut()
                                .set_string(b"remain-on-exit-format", b"", false);
                        }
                    });
                    selected.push(first);
                    ignored.push(second);
                }
                let mut driver = RoleDriver::start(owner).unwrap();
                let mut waiters = Vec::new();
                let mut sinks = Vec::new();
                for &key in &selected {
                    let client = register_test_client(&core, b"reap-waiter");
                    let (wait, release) = waiting_command(&core, Some(client));
                    clients
                        .queue()
                        .with_item(wait, |item| {
                            item.state()
                                .set_current(ResolvedTarget {
                                    pane: Some(key),
                                    ..ResolvedTarget::ZEROED
                                })
                        });
                    sinks.push(
                        Events::new(
                            core.events_borrow()
                                .dispatch(),
                        )
                        .add_sink(b"pane-died", SinkKind::WaitFor(wait)),
                    );
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                    assert_eq!(
                        clients
                            .queue()
                            .running(QueueOwner::Client(client)),
                        None
                    );
                    let exited = core
                        .server_borrow()
                        .state()
                        .pane_waits()
                        .set(key, Some(wait))
                        .expect("an item installs an exit source");
                    waiters.push((key, client, release, exited));
                }
                assert_eq!(
                    mux.with_registry_and_pane_process(|registry, processes| ServerChildren::new(
                        registry, processes
                    )
                    .panes(4242, true)),
                    [selected[1], selected[0]]
                );

                // When
                server_child_exited(&core, 4242, WaitStatus::from_raw(23 << 8));

                // Then: the return boundary exposes these facts, not an independent callback for each write.
                assert!(trace(&core).is_empty(), "reap only queues policy, it does not notify synchronously");
                for (key, client, _, exited) in waiters
                    .iter_mut()
                    .rev()
                {
                    let (key, client) = (*key, *client);
                    let awaits_status = pane_wait::awaits_exit_status(core.server_borrow(), key);
                    assert!(!awaits_status, "the exit finished the wait and no editor is open");
                    mux.with_registry_and_pane_process_mut(|registry, processes| {
                        let pane = registry
                            .pane_mut(key)
                            .unwrap();
                        let record = processes
                            .get(key)
                            .unwrap();
                        assert_eq!(
                            record
                                .process()
                                .exit_status(),
                            23 << 8
                        );
                        assert!(
                            pane.flags()
                                .contains(PaneFlags::EXITED | PaneFlags::STATUSREADY)
                        );
                        assert!(
                            !pane
                                .flags()
                                .contains(PaneFlags::STATUSDRAWN)
                        );
                        assert!(
                            pane.is_destroy_ready(
                                PaneStreamFacts::for_destroy_check(
                                    pane.id()
                                        .get(),
                                    record.io()
                                ),
                                awaits_status,
                            )
                        );
                    });
                    assert!(Panes::new(mux).respawn_needs_close(key));
                    assert_eq!(
                        Pin::new(exited).poll(&mut Context::from_waker(Waker::noop())),
                        Poll::Ready(Some(())),
                        "the exit finishes each pane wait"
                    );
                    clients.with_clients(|clients| {
                        assert!(matches!(
                            clients
                                .client(client)
                                .unwrap()
                                .exit_reply(),
                            ExitReply::Exit {
                                status: 23,
                                ..
                            }
                        ))
                    });
                    record(
                        core.server_borrow(),
                        if key == selected[1] {
                            "window 1 raw status and wait ready; ServerDestroy pending"
                        } else {
                            "window 2 raw status and wait ready; ServerDestroy pending"
                        },
                    );
                }
                mux.with_registry_and_pane_process(|registry, processes| {
                    for &key in &ignored {
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        assert_eq!(
                            processes
                                .get(key)
                                .unwrap()
                                .process()
                                .exit_status(),
                            0
                        );
                        assert!(
                            !pane
                                .flags()
                                .intersects(PaneFlags::EXITED | PaneFlags::STATUSREADY)
                        );
                    }
                });
                for &key in &ignored {
                    assert!(!Panes::new(mux).respawn_needs_close(key));
                }
                record(core.server_borrow(), "later matches untouched");
                pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
                assert_eq!(
                    trace(&core),
                    [
                        "window 1 raw status and wait ready; ServerDestroy pending",
                        "window 2 raw status and wait ready; ServerDestroy pending",
                        "later matches untouched",
                        "PaneDied observes completed wait and raw status",
                        "PaneDied observes completed wait and raw status"
                    ]
                );
                for sink in sinks {
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .remove_sink(sink);
                }
                for (_, client, release, _) in waiters {
                    assert!(!release.is_abandoned());
                    release.complete(());
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                }
                driver.shutdown();
            })
            .unwrap();
        }
    }

    mod maintenance {
        use bstr::BString;
        use soma_client::client_view::ClientView;
        use soma_client::exit_reply::ExitReply;
        use soma_server::server_timer::{ServerTimer, ServerTimerOwner};

        use super::super::*;
        use crate::test_fixtures::clients::register_test_client;

        /// Given an idle root, when its tidy deadline fires, then maintenance rearms only that root.
        #[test]
        fn tidy_rearms_the_root_local_deadline() {
            use soma_runtime::runtime_startup;

            use crate::core::test_support;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = test_support::test_core();
            let other = test_support::test_core();

            // When
            server_handle_tidy_due(&core);

            // Then
            assert!(
                core.server_borrow()
                    .timers()
                    .is_armed(ServerTimerOwner::Server, ServerTimer::Tidy)
            );
            assert!(
                !other
                    .server_borrow()
                    .timers()
                    .is_armed(ServerTimerOwner::Server, ServerTimer::Tidy)
            );
        }

        /// Given an active unattached client, when shutdown starts, then it gets the shutdown exit kind.
        #[test]
        fn shutdown_requests_the_shutdown_exit_kind() {
            use crate::core::test_support;
            // Given
            let core = test_support::test_core();
            let key = register_test_client(&core, b"shutdown");

            // When
            ServerActions::new(core.server_borrow()).send_exit();

            // Then
            ClientView::new(core.client_borrow(), key).read(|client| {
                assert!(
                    client
                        .flags()
                        .contains(ClientFlags::EXIT)
                );
                assert_eq!(client.exit_reply(), &ExitReply::Shutdown);
                assert_eq!(client.session_key(), None);
            });
        }

        /// Shutdown reclaims both ordinary and suspended live clients' pending term owners before root drop.
        #[test]
        fn shutdown_reclaims_all_registered_client_terms() {
            use std::os::unix::net;

            use crate::core::test_support;
            use crate::{connection, test_fixtures as command_test_support, test_fixtures as app_test_support};
            run_role(|| async {
                let root = test_support::test_core();
                let core = root.shared_state();
                let clients = core.client_borrow();
                command_test_support::initialize_options(core.mux_borrow());
                let mut driver = RoleDriver::start(root).unwrap();
                let mut keys = Vec::new();
                let mut peers = Vec::new();
                for suspended in [false, true] {
                    let (socket, peer) = net::UnixStream::pair().unwrap();
                    let key = app_test_support::connect_client(&core, &mut driver, socket.into());
                    let term = app_test_support::create_term(
                        &core,
                        key,
                        b"shutdown",
                        &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
                    )
                    .unwrap();
                    assert!(
                        ClientView::new(clients, key)
                            .update(|client| {
                                if suspended {
                                    client.suspend();
                                }
                                client
                                    .tty_mut()
                                    .install_term(term)
                            })
                            .is_none()
                    );
                    keys.push(key);
                    peers.push(peer);
                }
                assert_eq!(
                    clients
                        .tty()
                        .terms_newest_first()
                        .len(),
                    2
                );

                ServerActions::new(core.server_borrow()).send_exit();
                assert!(ClientView::new(clients, keys[0]).read(|client| {
                    client
                        .flags()
                        .contains(ClientFlags::EXIT)
                }));
                // The ordinary client acknowledges shutdown by disconnecting; the suspended one is already lost.
                connection::dispatch::dispatch(core.command_borrow(), keys[0], None, driver.peers_mut());
                assert!(!clients.with_clients(|clients| clients.has_active_clients()));
                assert_eq!(
                    clients
                        .tty()
                        .terms_newest_first()
                        .len(),
                    2,
                    "owners must wait for deferred reclamation"
                );

                shutdown_server(&core, &mut driver).await;

                assert!(
                    clients
                        .tty()
                        .terms_newest_first()
                        .is_empty(),
                    "shutdown retained term registrations"
                );
                assert_eq!(
                    clients.with_clients(|clients| clients
                        .client_storage_keys()
                        .count()),
                    0
                );
            })
            .unwrap();
        }
    }

    mod child_signals {
        use std::os::unix::process::CommandExt;
        use std::process::Command;

        use soma_log::logger::{log_add_level, log_close, log_open};

        use super::super::*;

        /// Given a retained pane, when its child exits, then the raw status and exit flags reach the pane.
        #[test]
        fn retained_pane_records_the_child_exit_before_remain_on_exit() {
            use soma_mux::window;
            use soma_runtime::runtime_startup;

            use crate::core::test_support;
            use crate::test_fixtures as app_test_support;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = test_support::test_core();
            let (_, key, _) = app_test_support::split_window(&core, 81, 24);
            core.mux_borrow()
                .with_pane_process_mut(key, |record| {
                    record
                        .process_mut()
                        .set_pid(Some(12345))
                })
                .unwrap();
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    pane.options_mut()
                        .set_number(b"remain-on-exit", 1);
                    pane.options_mut()
                        .set_string(b"remain-on-exit-format", b"", false);
                });
            let root = core.shared_state();

            // When
            server_child_exited(&root, 12345, WaitStatus::from_raw(23 << 8));

            // Then
            root.mux_borrow()
                .with_registry_and_pane_process(|registry, processes| {
                    let pane = registry
                        .pane(key)
                        .expect("retained pane disappeared");
                    assert_eq!(
                        processes
                            .get(key)
                            .unwrap()
                            .process()
                            .exit_status(),
                        23 << 8,
                        "raw wait status"
                    );
                    assert!(
                        pane.flags()
                            .contains(window::flags::PaneFlags::STATUSREADY | window::flags::PaneFlags::EXITED),
                        "exit flags {:?}",
                        pane.flags()
                    );
                });
        }

        /// Given an unrelated child's stop and exit, when drained, then both events cross process-group boundaries.
        #[test]
        fn any_child_wait_consumes_stops_and_exits_without_blocking() {
            use rustix::process::{Pid, WaitId, WaitOptions};
            use rustix::{io, process};
            use soma_runtime::runtime_startup;

            use crate::core::test_support;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = test_support::test_core();
            let core = owner.shared_state();
            let mut driver = RoleDriver::start(owner).unwrap();
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", "kill -STOP $$; exit 23"])
                .process_group(0);
            let mut child = command
                .spawn()
                .unwrap();
            let pid = Pid::from_raw(child.id() as i32).unwrap();
            let options = process::WaitIdOptions::STOPPED | process::WaitIdOptions::NOWAIT;
            process::waitid(WaitId::Pid(pid), options).unwrap();
            // When
            server_child_signal(&core, &mut driver.io_context());
            // Then
            assert!(
                matches!(process::waitpid(Some(pid), WaitOptions::NOHANG | WaitOptions::UNTRACED), Ok(None)),
                "stop event was not drained"
            );
            // When
            child_signal::signal_child(child.id(), ChildSignal::Continue).unwrap();
            let options = process::WaitIdOptions::EXITED | process::WaitIdOptions::NOWAIT;
            process::waitid(WaitId::Pid(pid), options).unwrap();
            server_child_signal(&core, &mut driver.io_context());
            server_child_signal(&core, &mut driver.io_context());
            // Then
            assert_eq!(
                child
                    .try_wait()
                    .unwrap_err()
                    .raw_os_error(),
                Some(io::Errno::CHILD.raw_os_error()),
                "exit event was not reaped"
            );
        }

        /// Given delivered signals, when logged, then their names and the role transitions stay intact.
        #[test]
        fn signal_logs_name_the_signals() {
            use std::fs;

            use soma_test_harness::child_run::{child_log, new_run_root, run_child};
            // Given
            let root = new_run_root("server-signals");
            // When
            let output = run_child(
                &root,
                "SOMA_SERVER_SIGNAL_CHILD",
                "role::server::tests::child_signals::signal_log_child",
            );
            // Then
            assert!(
                output
                    .status
                    .success(),
                "signal child failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let log = child_log(&root, "tmux-signals-");
            assert!(log.contains("server_signal: SIGUSR1"), "SIGUSR1 text: {log}");
            assert!(log.contains("server_signal: SIGCHLD"), "SIGCHLD text: {log}");
            fs::remove_dir_all(root).unwrap();
        }

        /// A child owns the process logger so no other test's destination or signal state changes.
        #[test]
        fn signal_log_child() {
            use std::env;

            use soma_runtime::runtime_startup;

            use crate::core::test_support;
            if env::var_os("SOMA_SERVER_SIGNAL_CHILD").is_none() {
                return;
            }
            log_add_level();
            log_open(b"signals");
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = test_support::test_core();
            let core = owner.shared_state();
            let mut driver = RoleDriver::start(owner).unwrap();
            server_signal(&core, Signal::USR1.as_raw(), driver.io_state());
            let state = core
                .server_borrow()
                .state();
            assert!(
                state
                    .listener_rebuild_requested()
                    .get()
            );
            server_signal(&core, Signal::CHILD.as_raw(), driver.io_state());
            log_close();
        }
    }

    mod client_snapshots {
        use super::super::*;

        /// Given a client snapshot, when an owner is detached and another accepted, then traversal
        /// keeps acceptance order, skips the detached key and defers the new client to the next snapshot.
        #[test]
        fn detached_and_new_clients_do_not_change_the_current_snapshot() {
            use crate::core::test_support;
            use crate::test_fixtures::clients::register_test_client;
            // Given
            let core = test_support::test_core();
            let clients = core.client_borrow();
            let insert = || register_test_client(&core, b"snapshot");
            let first = insert();
            let detached = insert();
            let last = insert();
            let keys = clients.with_clients(|clients| clients.client_keys());

            // When
            assert!(clients.with_clients_mut(|clients| clients.detach_client(detached)));
            let added = insert();
            let visited: Vec<_> = keys
                .into_iter()
                .filter(|key| {
                    clients.with_clients(|clients| {
                        clients
                            .active_client(*key)
                            .is_some()
                    })
                })
                .collect();

            // Then
            assert_eq!(visited, [first, last], "snapshot order and liveness");
            assert_eq!(clients.with_clients(|clients| clients.client_keys()), [first, last, added], "next turn");
        }

        /// Given two role roots, when a client is registered in one, then the other root stays empty.
        #[test]
        fn client_presence_is_root_local() {
            use crate::core::test_support;
            use crate::test_fixtures::clients::register_test_client;
            // Given
            let first = test_support::test_core();
            let second = CoreState::new();
            // When
            register_test_client(&first, b"root-local");
            // Then
            assert!(
                first
                    .client_borrow()
                    .with_clients(|clients| clients.has_active_clients()),
                "first root has a client"
            );
            assert!(
                !second
                    .client_borrow()
                    .with_clients(|clients| clients.has_active_clients()),
                "second root has no client"
            );
        }
    }

    mod role_time {
        use super::super::*;

        /// Given two roots, when one turn clock is updated, then readers see only their borrowed root's value.
        #[test]
        fn turn_time_is_root_local_and_initially_unset() {
            // Given
            let first = CoreState::new();
            let second = CoreState::new();
            assert_eq!(
                first
                    .turn_clock()
                    .now(),
                0,
                "new root has no completed turn"
            );

            // When
            first
                .turn_clock()
                .sample(123);

            // Then
            assert_eq!(
                first
                    .turn_clock()
                    .now(),
                123,
                "explicit root's turn time"
            );
            assert_eq!(
                second
                    .turn_clock()
                    .now(),
                0,
                "another root's turn time is unchanged"
            );
        }
    }

    mod marked_pane {
        use super::super::*;
        use crate::test_fixtures::clients::session;
        use crate::test_fixtures::{initialize_options, link_window, split_window};

        #[test]
        fn linked_window_mark_survives_other_unlink_but_not_its_own_link() {
            use soma_server::{session_links, window_lifecycle};

            use crate::core::test_support;
            let core = test_support::test_core();
            let mux_pack = core.mux_borrow();
            let (first, second) = (session(&core, b"marked"), session(&core, b"linked"));
            let link = link_window(&core, first, 3, b"shared");
            let (window, pane) = mux_pack.with_registry(|registry| {
                let window = registry
                    .winlink(link)
                    .unwrap()
                    .window_key()
                    .unwrap();
                (
                    window,
                    registry
                        .window(window)
                        .unwrap()
                        .active_key()
                        .unwrap(),
                )
            });
            let other = session_links::attach(core.server_borrow(), second, window, 7).unwrap();
            let mux = mux_pack.mux();
            mux.set_marked(Some(first), Some(link), Some(pane));
            assert!(mux.has_valid_mark());
            assert!(mux.is_marked(Some(first), Some(link), Some(pane)));
            assert!(!mux.is_marked(Some(second), Some(other), Some(pane)));

            window_lifecycle::remove_link(core.server_borrow(), other, None);
            assert!(mux.has_valid_mark(), "unlinking another session invalidated the mark");
            assert_eq!(
                mux.marked()
                    .winlink_key(),
                Some(link)
            );

            let replacement = session_links::attach(core.server_borrow(), second, window, 7).unwrap();
            window_lifecycle::remove_link(core.server_borrow(), link, None);
            assert!(!mux.has_valid_mark(), "unlinked mark still validated");
            assert!(!mux.is_marked(Some(first), Some(link), Some(pane)));
            assert_eq!(
                mux.marked()
                    .winlink_key(),
                Some(link),
                "validation cleared the mark"
            );
            mux_pack.with_registry(|registry| {
                assert!(
                    registry
                        .winlink(link)
                        .is_some(),
                    "unlink did not defer link storage reclamation"
                );
                assert!(
                    registry
                        .window(window)
                        .is_some()
                );
                assert!(
                    registry
                        .pane(pane)
                        .is_some()
                );
                assert_eq!(
                    registry
                        .winlink(replacement)
                        .unwrap()
                        .window_key(),
                    Some(window)
                );
            });
        }

        #[test]
        fn killing_an_unmarked_pane_preserves_the_mark_and_killing_marked_clears_it() {
            use soma_server::session_links;

            use crate::core::test_support;
            for kill_marked in [false, true] {
                let core = test_support::test_core();
                initialize_options(core.mux_borrow());
                let session = session(&core, b"panes");
                let (window, first, second) = split_window(&core, 81, 24);
                let link = session_links::attach(core.server_borrow(), session, window, 3).unwrap();
                let actions = ServerActions::new(core.server_borrow());
                let mux = core
                    .mux_borrow()
                    .mux();
                mux.set_marked(Some(session), Some(link), Some(first));
                assert!(mux.has_valid_mark());

                actions.kill_pane(if kill_marked { first } else { second });
                let marked = mux.marked();
                if kill_marked {
                    assert!(!mux.has_valid_mark(), "killed pane still validated");
                    assert_eq!(marked.session_key(), None);
                    assert_eq!(marked.winlink_key(), None);
                    assert_eq!(
                        marked
                            .snapshot()
                            .window,
                        None
                    );
                    assert_eq!(marked.pane_key(), None);
                    assert_eq!(
                        marked
                            .snapshot()
                            .index,
                        None
                    );
                } else {
                    assert!(mux.has_valid_mark(), "killing another pane invalidated the mark");
                    assert_eq!(marked.pane_key(), Some(first));
                }
            }
        }
    }

    mod socket_errors {
        use bstr::BString;
        use soma_error::error::{Error, ServerError};

        use super::super::*;

        /// Given OS and non-OS failures, when fatal diagnostics select their error, then the old fallback remains.
        #[test]
        fn io_failures_keep_os_codes_and_invalid_argument_fallback() {
            // Given
            for (error, expected) in
                [(io::Error::from_raw_os_error(13), 13), (io::Error::other("not an OS error"), 22)]
            {
                // When / Then
                assert_eq!(fatal_io_error(error).raw_os_error(), Some(expected));
            }
        }

        /// Given an overlong socket path, when creating a listener, then its raw path survives the error.
        #[test]
        fn oversized_paths_are_rejected_without_a_listener() {
            use crate::core::test_support;
            // Given
            let core = test_support::test_core();
            let mut path = vec![b'x'; 108];
            path[0] = 0xff;
            core.set_socket_path(BString::from(path.clone()));
            // When
            let server = core.server_borrow();
            let result = create_server_socket(
                &server
                    .socket_path()
                    .borrow(),
                ClientFlags::empty(),
            );
            // Then
            let Err(message) = result else {
                panic!("oversized socket path created a listener")
            };
            let mut expected = b"error creating ".to_vec();
            expected.extend_from_slice(&path);
            expected.extend_from_slice(b" (File name too long)");
            assert_eq!(message.message(), expected, "socket path length error");
        }

        /// Given a non-UTF-8 socket path, when creating an error, then path bytes and error framing stay intact.
        #[test]
        fn error_messages_preserve_socket_path_bytes() {
            use rustix::io;
            // Given
            let path = b"socket-\xff";
            // When
            let error = Error::from(ServerError::SocketCreate {
                path: BString::from(path.as_slice()),
                source: io::Errno::NAMETOOLONG.into(),
            });
            // Then
            assert_eq!(error.message(), b"error creating socket-\xff (File name too long)");
        }

        /// Given a symlink loop, when its socket error is formatted, then libc wording and raw bytes survive.
        #[test]
        fn symlink_loop_keeps_libc_wording() {
            use rustix::io;
            // Given
            let path = b"socket-\xff";
            // When
            let error = Error::from(ServerError::SocketCreate {
                path: BString::from(path.as_slice()),
                source: io::Errno::LOOP.into(),
            });
            // Then
            assert_eq!(error.message(), b"error creating socket-\xff (Too many levels of symbolic links)");
        }
    }
}
