#![allow(unsafe_code)]

use crate::client::create_client_from_fd;
use crate::server::ServerActions;
use crate::server::ServerBorrow;
use crate::server::ServerChildren;
use crate::server::server_client_loop;

use crate::command::queue::cmdq_next;
use crate::control::ControlClients;
use crate::events::Events;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::error::{Error, Message, ServerError};
use crate::kernel::model_key::ClientKey;
use crate::runtime::identity::ResourceId;
use crate::server::ServerSocket;
use crate::server::acl::ServerAcl;
use nix::sys::signal::Signal;
use rustix::process::{WaitOptions, wait};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener as StdUnixListener;
use tokio::net::UnixListener;
use tokio::sync::watch;

use crate::app::driver::{IoState, RoleDriver, run_role};
use crate::app::role::client::ServerLock;
use crate::app::{CoreOwner, core::CoreState};
use crate::process::Process;
use crate::process::{DaemonFork, proc_clear_signals, proc_fork_and_daemon};
use crate::process::{job_check_died, job_still_running};
use crate::runtime::BootstrapSignals;

use crate::command::key::bind::key_bindings_init;
use crate::config::options::OptionOwner;
use crate::config::widths::update_widths;
use crate::emulator::keys::input_key_build;
use crate::platform::log::log_get_level;
use crate::platform::write_stderr;
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer};
use crate::runtime::{
    IoTaskKind, QuiesceIntent, QuiesceOutcome, ResourceLifecycle, TaskMetadata, UnregisteredResource,
};
use crate::tmux_transport::{SocketAccess, create_listener, run_listener};
use crate::tty::tty_create_log;
use crate::ui::prompt::history_view::PromptHistoryView;
use jiff::Timestamp;

/// Server-side listener supervision: the active epoch and cancellation handle plus roots awaiting retirement.
/// Sockets and join obligations belong to the driver; replaced listeners remain tracked until quiescence.
struct ServerListenerState {
    active: Option<(ResourceId, ResourceEpoch, watch::Sender<bool>)>,
    retired: Vec<ResourceId>,
}

impl ServerListenerState {
    /// Starts without an active listener or retired resource roots.
    fn empty() -> Self {
        Self {
            active: None,
            retired: Vec::new(),
        }
    }

    /// Transfers the owned socket into the listener task's resource root.
    /// Requires the role runtime and local task set. Registration or task-admission failure is fatal.
    /// Installs the replacement before cancelling and quiescing the old listener, whose root is retired later.
    fn install(&mut self, listener: StdUnixListener, driver: &mut RoleDriver) {
        if let Err(error) = listener.set_nonblocking(true) {
            crate::fatal!(fatal_io_error(error), "set listener nonblocking");
        }
        let listener = match UnixListener::from_std(listener) {
            Ok(listener) => listener,
            Err(error) => crate::fatal!(fatal_io_error(error), "register server listener"),
        };
        let (resource, source, lease, data) = {
            let state = driver.io_state();
            let mut context = state.context();
            let io = context.io();
            let resource = io
                .resources_mut()
                .try_register(UnregisteredResource::listener(listener))
                .unwrap_or_else(|_| crate::fatal!(io::Error::last_os_error(), "register listener root"));
            let source = io
                .resources()
                .source(resource)
                .expect("listener has no epoch");
            let lease = io
                .resources()
                .try_lease_transport(resource)
                .unwrap_or_else(|_| crate::fatal!(io::Error::last_os_error(), "lease listener root"));
            (resource, source, lease, io.data_entry())
        };
        let accepted = driver
            .io_state()
            .accepted_input()
            .clone();
        let (cancel, cancel_receiver) = watch::channel(false);
        driver
            .try_spawn_io_task(
                TaskMetadata::new(source, IoTaskKind::ListenerAccept),
                run_listener(source, lease, accepted, cancel_receiver, ResourceFlowProducer::new(source, data)),
            )
            .unwrap_or_else(|_| crate::fatal!(io::Error::last_os_error(), "spawn listener task"));
        if let Some((old_resource, _, old_cancel)) = self
            .active
            .replace((resource, source, cancel))
        {
            old_cancel.send_replace(true);
            let mut io = driver.io_context();
            let _ = io
                .io()
                .resources_mut()
                .begin_quiesce(old_resource, QuiesceIntent::Close);
            self.retired
                .push(old_resource);
        }
    }

    /// Applies a requested socket rebuild, admits a bounded batch of connections, then retires old roots.
    /// Implements the core-side part of upstream `server_accept()`: stale-epoch or shutdown handoffs
    /// are dropped, and denied clients receive an exit message. Rebuild failure leaves the old listener
    /// active; a faulted active listener is fatal. No registry borrow crosses client creation.
    fn drive(&mut self, core: &CoreState, driver: &mut RoleDriver) {
        let mut io = driver.io_context();
        let resources = io
            .io()
            .resources();
        if let Some((resource, _, _)) = self
            .active
            .as_ref()
            && matches!(resources.lifecycle(*resource), Ok(ResourceLifecycle::Faulted(_)))
        {
            crate::fatal!(io::Error::last_os_error(), "server listener task failed");
        }
        let server = core.server_borrow();
        self.rebuild_if_requested(server, driver);
        let active_source = self
            .active
            .as_ref()
            .map(|(_, source, _)| *source);
        let mut accepted_count = 0;
        while accepted_count < crate::app::driver::PEER_DISPATCH_QUANTUM {
            let Some(accepted) = driver.take_accepted() else {
                break;
            };
            let exit_requested = server
                .state()
                .exit_requested()
                .get();
            if Some(accepted.source) != active_source || exit_requested {
                accepted_count += 1;
                continue;
            }
            let (mut io, peers) = driver.io_context_and_peers();
            let client_key =
                crate::server::client_lifecycle::create(server, accepted.connection, peers, io.process_io());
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
            accepted_count += 1;
        }
        let mut io = driver.io_context();
        let resources = io
            .io()
            .resources_mut();
        self.retired
            .retain(|resource| !matches!(resources.finish_quiesce(*resource), Ok(QuiesceOutcome::Closed)));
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

    /// Stops active admission and begins listener quiescence, retaining the root ID for later retirement.
    /// Does not wait for the listener task to join; no active listener is a no-op.
    fn cancel(&mut self, driver: &mut RoleDriver) {
        if let Some((resource, _, cancel)) = self
            .active
            .take()
        {
            cancel.send_replace(true);
            let mut io = driver.io_context();
            let _ = io
                .io()
                .resources_mut()
                .begin_quiesce(resource, QuiesceIntent::Close);
            self.retired
                .push(resource);
        }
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
        crate::fatal!(fatal_io_error(error), "creating Tokio server runtime failed");
    }
    std::process::exit(0);
}

/// Makes a client of a connected socket the way the server adopts its starting client's (`server_start()` handing
/// the fork's socket to `server_client_create()`), with the server's presentation setup; tests connect clients the same way.
pub(crate) fn adopt_client_socket(core: &CoreState, driver: &mut RoleDriver, fd: OwnedFd) -> ClientKey {
    let (mut io, peers) = driver.io_context_and_peers();
    let key = create_client_from_fd(core.client_borrow(), fd, peers, io.process_io());
    crate::server::client_lifecycle::initialize_view(core.server_borrow(), key);
    key
}

/// Port of `server_create_socket()`'s policy around the transport's socket: the default socket admits the owner's
/// group, and every failure names the raw path bytes, as C prints them.
fn create_server_socket(path: &[u8], flags: ClientFlags) -> crate::kernel::error::Result<StdUnixListener> {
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
        io::Error::from(rustix::io::Errno::INVAL)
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
    crate::runtime::trace::runtime_start(|| crate::app::role::ROLE_SERVER);
    let mut driver = match RoleDriver::start(core) {
        Ok(driver) => driver,
        Err(error) => crate::fatal!(fatal_io_error(error), "starting Tokio server backend failed"),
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
        Process::start(&socket_path, b"server", signals.original(), soma_tmux_ipc::PROTOCOL_VERSION),
        server_signal,
    );
    server_signal(core_state, Signal::SIGCHLD as i32, driver.io_state());
    if let Err(error) = signals.restore() {
        crate::fatal!(fatal_io_error(error), "restoring Tokio server signals failed");
    }
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::runtime_ready(|| crate::app::role::ROLE_SERVER);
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
            server_loop(core_state, driver)
        })
        .await
    {
        crate::fatal!(fatal_io_error(error), "Tokio server role loop failed");
    }
    // Step 4: stop admission, close owners, flush peers and join tasks before dropping either root hold.
    listener.cancel(&mut driver);
    shutdown_server(core_state, &mut driver).await;
    drop(driver);
    drop(root);
    crate::resource_probe::record_shutdown_completed(crate::app::resource_census::after_owners);
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::runtime_stop();
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::runtime_stopped();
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
            std::process::exit(1);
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
        crate::fatal!(fatal_io_error(error), "closing server file and format owners failed");
    }
    let deferred_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while driver.has_deferred_frees() {
        driver.dispatch_deferred_frees();
        if tokio::time::Instant::now() >= deferred_deadline {
            crate::fatal!(
                io::Error::last_os_error(),
                "server deferred frees did not close before shutdown deadline"
            );
        }
        tokio::task::yield_now().await;
    }
    if let Err(error) = driver
        .shutdown_peers()
        .await
    {
        crate::fatal!(fatal_io_error(error), "flushing Tokio server role failed");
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
    if let Err(error) = driver
        .shutdown()
        .await
    {
        crate::fatal!(fatal_io_error(error), "joining Tokio server tasks failed");
    }
}
/// Runs the global queue, then each identified or dead client's queue, until a pass makes no progress.
/// Port of `server_loop()`'s `cmdq_next()` loop; unidentified clients keep their items for a later turn.
fn drain_command_queues(core: &CoreState, driver: &mut RoleDriver) {
    loop {
        let mut items = cmdq_next(core.command_borrow(), None, &mut driver.io_context());
        let clients = command_clients(core);
        for key in clients {
            let can_run = core
                .client_borrow()
                .with_clients(|clients| {
                    let Some(client) = clients.client(key) else {
                        return false;
                    };
                    client
                        .flags()
                        .contains(ClientFlags::DEAD)
                        || client
                            .flags()
                            .contains(ClientFlags::IDENTIFIED)
                });
            if can_run {
                items += cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context());
            }
        }
        if items == 0 {
            break;
        }
    }
}

/// Runs synchronous server work and decides whether the process role may leave its loop.
/// Port of `server_loop()`: freezes pending-work counts, reclaims deferred owners, samples the clock,
/// dispatches I/O owners, drains runnable command queues and performs client/control maintenance.
/// Returns zero while exit policy, sessions, attached/active clients, jobs or pending cleanup require
/// another turn; otherwise flushes wait channels and returns one. No async wait occurs here.
fn server_loop(core: &CoreState, driver: &mut RoleDriver) -> i32 {
    // Step 1: freeze all pending-work counts before reentrant reclamation and owner dispatch.
    let mut format_remaining = driver.format_start_turn_cutoff();
    let mut file_remaining = driver.file_done_turn_cutoff();
    let mut job_remaining = driver.job_request_turn_cutoff();
    driver.dispatch_deferred_frees();
    let now = Timestamp::now().as_second();
    core.turn_clock()
        .sample(now);
    driver.dispatch_tty_events();
    driver.dispatch_job_requests(&mut job_remaining);
    driver.dispatch_jobs();
    driver.dispatch_endpoints();
    crate::command::pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
    driver.dispatch_format_starts(&mut format_remaining);
    driver.dispatch_file_work(&mut file_remaining);
    // Step 2: drain global then eligible client queues until neither makes progress.
    drain_command_queues(core, driver);
    // Step 3: deadline, client and control effects retain their established turn order. Upstream runs timer
    // callbacks before `server_loop()` drains the queues; deadlines dispatch after the drain here, so the commands
    // they queue or continue drain again before client maintenance instead of waiting for an unrelated wakeup.
    if driver.dispatch_client_deadlines() != 0 {
        drain_command_queues(core, driver);
    }
    server_client_loop(core.server_borrow(), &mut driver.io_context());
    crate::command::pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
    crate::control::control_lifecycle_dispatch(
        core.control_borrow(),
        driver
            .io_context()
            .io(),
    );
    let control_exit_requested = ControlClients::new(core.control_borrow()).dispatch();
    // An exit requested by that dispatch (stdin EOF) completes only in the client loop's exit check, which upstream
    // reaches through the next `server_loop()`; nothing else may wake this server, so ask for that turn.
    if control_exit_requested
        || driver.has_pending_file_done()
        || driver.has_pending_format_start()
        || driver.has_pending_job_request()
    {
        driver
            .io_context()
            .io()
            .request_core_turn();
    }
    // Step 4: exit policy is evaluated only after all maintenance and pending-work wakeups.
    i32::from(server_should_exit(core, driver))
}

/// Snapshots active clients followed by retained dead clients whose queues still need draining.
/// # Panics
/// Storage iteration must yield valid client keys until its read borrow ends.
fn command_clients(core: &CoreState) -> Vec<ClientKey> {
    core.client_borrow()
        .with_clients(|clients| {
            let mut keys = clients.client_keys();
            keys.extend(
                clients
                    .client_storage_keys()
                    .filter(|key| {
                        clients
                            .client(*key)
                            .expect("stored client exists")
                            .flags()
                            .contains(ClientFlags::DEAD)
                            && clients
                                .active_client(*key)
                                .is_none()
                    }),
            );
            keys
        })
}

/// Port of `server_loop()`'s exit policy; wait-channel flush occurs only after sessions/attachments permit exit.
/// True permits role exit; false requires another turn, including pending cleanup and live jobs.
/// # Panics
/// Active traversal keys must name retained clients during the attachment snapshot.
fn server_should_exit(core: &CoreState, driver: &mut RoleDriver) -> bool {
    let state = core;
    let owner = OptionOwner::Global;
    let exit_empty = state
        .options(owner)
        .number(b"exit-empty")
        != 0;
    let exit_unattached = state
        .options(owner)
        .number(b"exit-unattached")
        != 0;
    let server_state = state
        .server_borrow()
        .state();
    let exit_requested = server_state
        .exit_requested()
        .get();
    if !exit_empty && !exit_requested {
        return false;
    }
    if !exit_unattached
        && core
            .mux_borrow()
            .with_registry(|registry| {
                registry
                    .first_session_key()
                    .is_some()
            })
    {
        return false;
    }
    let attached = core
        .client_borrow()
        .with_clients(|clients| {
            clients
                .client_keys()
                .into_iter()
                .any(|key| {
                    clients
                        .client(key)
                        .expect("active client disappeared")
                        .session_key()
                        .is_some()
                })
        });
    if attached {
        return false;
    }
    crate::server::wait_release::flush(state.server_borrow());
    if core
        .client_borrow()
        .with_clients(|clients| clients.has_active_clients())
    {
        return false;
    }
    if job_still_running(
        driver
            .io_context()
            .process_io()
            .jobs(),
    ) != 0
    {
        return false;
    }
    if driver.has_pending_file_done() || driver.has_pending_format_start() || driver.has_pending_job_request() {
        return false;
    }
    if driver.has_deferred_frees() {
        return false;
    }
    true
}

/// Handles a standard signal delivered by the driver, not from an OS signal-handler context.
/// Port of `server_signal()`: TERM/INT request shutdown, CHLD drains child statuses, USR1 requests
/// listener rebuild on a later turn, and each USR2 delivery toggles process logging.
fn server_signal(core: &CoreState, signal: i32, io_state: &mut IoState) {
    let signal = Signal::try_from(signal).expect("driver delivers standard signals");
    crate::log_debug!("server_signal: {}", signal.as_str());
    let server = core.server_borrow();
    match signal {
        Signal::SIGINT | Signal::SIGTERM => {
            let state = server.state();
            state
                .exit_requested()
                .set(true);
            ServerActions::new(server).send_exit();
        }
        Signal::SIGCHLD => {
            server_child_signal(core, &mut io_state.context());
        }
        Signal::SIGUSR1 => {
            let state = server.state();
            state
                .listener_rebuild_requested()
                .set(true);
        }
        Signal::SIGUSR2 => {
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
fn server_child_signal(core: &CoreState, io: &mut crate::server::ServerIo<'_>) {
    loop {
        let (pid, status) = match wait(WaitOptions::NOHANG | WaitOptions::UNTRACED) {
            Ok(Some(child)) => child,
            Ok(None) | Err(rustix::io::Errno::CHILD) => return,
            Err(error) => crate::fatal!(error, "waitpid failed"),
        };
        let pid = pid.as_raw_pid();
        let status = status.as_raw();
        if status & 0xff == 0x7f {
            server_child_stopped(core, pid, status, io);
        } else if status & 0x7f == 0
            // C `WIFSIGNALED`: truncate to i8 so bit 7 of the 7-bit status becomes the sign.
            || ((status & 0x7f) + 1) as i8 as i32 >> 1 > 0
        {
            server_child_exited(core, pid, status, io);
        }
    }
}
/// Applies a reaped PID's raw wait status to matching panes before reporting it to the job registry.
/// Port of `server_child_exited()`: records exit flags, finishes pane wait/editor work, then destroys
/// panes only when their lifecycle is ready. PID matching does not transfer descriptor ownership.
fn server_child_exited(core: &CoreState, pid: i32, status: i32, io: &mut crate::server::ServerIo<'_>) {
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
                .get_mut(key)
                .expect("exited pane process disappeared")
                .process_mut();
            pane.record_exit_status(process, status);
            pane.id()
        });
        crate::log_debug!("%{} exited", id.get());
        crate::server::pane_wait::finish_wait(core.server_borrow(), key);
        if let Some(delivery) = crate::server::pane_editor::finish_editor(core.server_borrow(), key) {
            crate::command::spawn::deliver_editor(core.command_borrow(), delivery);
        }
        if mux.with_registry_and_pane_process(|registry, processes| {
            let record = processes
                .get(key)
                .expect("exited pane process disappeared");
            registry
                .pane(key)
                .expect("exited pane disappeared")
                .is_destroy_ready(
                    record.io(),
                    record
                        .process()
                        .wait_item(),
                    record
                        .process()
                        .editor_pending(),
                )
        }) {
            ServerActions::new(core.server_borrow()).destroy_pane(key, true);
        }
    }
    job_check_died(
        io.process_io()
            .jobs_mut(),
        pid,
        status,
    );
}
/// Handles a stopped child's raw wait status without marking it exited or reaped.
/// Port of `server_child_stopped()`: TTIN/TTOU stops are ignored; other matching pane groups receive
/// CONT with a PID fallback on failure, then the job registry receives the same stop status.
fn server_child_stopped(core: &CoreState, pid: i32, status: i32, io: &mut crate::server::ServerIo<'_>) {
    let stop_signal = (status & 0xff00) >> 8;
    if matches!(Signal::try_from(stop_signal), Ok(Signal::SIGTTIN | Signal::SIGTTOU)) {
        return;
    }
    let panes = core
        .mux_borrow()
        .with_registry_and_pane_process(|registry, processes| {
            ServerChildren::new(registry, processes).panes(pid, false)
        });
    let pid = nix::unistd::Pid::from_raw(pid);
    for _ in panes {
        if nix::sys::signal::killpg(pid, nix::sys::signal::Signal::SIGCONT).is_err() {
            let _ = nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT);
        }
    }
    job_check_died(
        io.process_io()
            .jobs_mut(),
        pid.as_raw(),
        status,
    );
}

#[cfg(test)]
pub(crate) mod tests {
    mod creation {
        use crate::app::test_support::connect_client;

        /// Given an inherited blocking socket, when registered, then it becomes nonblocking and owns a client pin.
        #[test]
        fn inherited_socket_becomes_a_nonblocking_client_peer() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let definition = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(definition, None);
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let (stream, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
            let observed = stream
                .try_clone()
                .unwrap();
            assert!(
                !rustix::fs::fcntl_getfl(&observed)
                    .unwrap()
                    .contains(rustix::fs::OFlags::NONBLOCK)
            );
            // When
            let key = connect_client(&core, &mut driver, stream.into());
            // Then
            assert!(
                rustix::fs::fcntl_getfl(&observed)
                    .unwrap()
                    .contains(rustix::fs::OFlags::NONBLOCK)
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
        use super::super::*;
        use crate::app::test_support::clients::register_test_client;
        use crate::kernel::mux_id::WindowId;
        use crate::mux::window::{PaneFlags, Panes};
        use crate::runtime::{EndpointEvent, NativeEndpoint};
        use crate::server::test_support::probe;
        use std::cell::RefCell;
        use std::rc::Rc;

        /// Given PTY EOF with a status waiter, when the real reap entry later runs,
        /// then missing status first blocks destruction and reap completes wait before the full server policy.
        #[test]
        fn eof_first_status_waiter_is_completed_by_later_reap_before_exit_notification() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let clients = core.client_borrow();
                let mux = core.mux_borrow();
                let (_, key, _) = crate::app::test_support::split_window(&core, 81, 24);
                let (pty, mut peer) = std::os::unix::net::UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                mux.with_pane_process_mut(key, |record| {
                    record
                        .process_mut()
                        .set_pid(4242)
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
                        .get_mut(key)
                        .unwrap()
                        .io_mut()
                        .install_endpoint(NativeEndpoint::create(pty.into(), true, true));
                });
                let mut driver = RoleDriver::start(owner).unwrap();
                let wait = clients
                    .admission()
                    .append(None, crate::command::test_support::waiting_command(core.client_borrow()));
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                let source = mux.with_registry_and_pane_process_mut(|registry, processes| {
                    registry
                        .pane(key)
                        .unwrap();
                    processes
                        .get_mut(key)
                        .unwrap()
                        .process_mut()
                        .set_wait_item(Some(wait));
                    let mut io = driver.io_context();
                    let (resources, ready) = io
                        .io()
                        .resources_and_endpoint_ready();
                    let record = processes
                        .get_mut(key)
                        .unwrap();
                    let endpoint = record
                        .io_mut()
                        .endpoint_mut()
                        .unwrap();
                    endpoint.open(resources, ready);
                    processes
                        .get(key)
                        .unwrap()
                        .io()
                        .endpoint()
                        .unwrap()
                        .source()
                        .unwrap()
                });
                let log = Rc::new(RefCell::new(Vec::new()));
                let callback_log = Rc::clone(&log);
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"pane-died",
                    probe::sink(move |event| {
                        let server = event.server();
                        let clients = server.clients();
                        let mux = server.mux();
                        assert_eq!(
                            clients
                                .queue()
                                .running(crate::queue::QueueOwner::Global),
                            Some(wait)
                        );
                        mux.with_registry_and_pane_process(|registry, processes| {
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            assert_eq!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .process()
                                    .exit_status(),
                                31 << 8
                            );
                            assert!(
                                pane.flags()
                                    .contains(PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN)
                            );
                            assert!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                                    .endpoint()
                                    .is_none()
                            );
                        });
                        callback_log
                            .borrow_mut()
                            .push("PaneDied observes resumed waiter");
                    }),
                );

                // When: deliver the existing terminal-event contract; real EOF servicing is pinned in panes tests.
                crate::server::window_pane_endpoint_event(
                    core.server_borrow(),
                    key,
                    source,
                    &EndpointEvent::Terminal {
                        cause: crate::runtime::StreamTerminalCause::Eof,
                    },
                );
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
                            processes
                                .get(key)
                                .unwrap()
                                .io(),
                            processes
                                .get(key)
                                .unwrap()
                                .process()
                                .wait_item(),
                            processes
                                .get(key)
                                .unwrap()
                                .process()
                                .editor_pending()
                        )
                    );
                });
                crate::command::pane_lifecycle::dispatch_lifecycle(
                    core.command_borrow(),
                    &mut driver.io_context(),
                );
                assert!(
                    mux.with_pane_process(key, |record| {
                        record
                            .io()
                            .descriptor()
                            .is_some()
                    })
                    .unwrap()
                );
                assert_eq!(
                    clients
                        .queue()
                        .running(crate::queue::QueueOwner::Global),
                    None
                );
                assert!(
                    log.borrow()
                        .is_empty()
                );
                log.borrow_mut()
                    .push("EOF without status leaves waiter and endpoint retained");
                server_child_exited(&core, 4242, 31 << 8, &mut driver.io_context());

                // Then
                assert_eq!(
                    clients
                        .queue()
                        .running(crate::queue::QueueOwner::Global),
                    Some(wait)
                );
                assert!(Panes::new(mux).respawn_needs_close(key));
                log.borrow_mut()
                    .push("later reap resumes waiter and queues ServerDestroy");
                crate::command::pane_lifecycle::dispatch_lifecycle(
                    core.command_borrow(),
                    &mut driver.io_context(),
                );
                use std::io::Read;
                assert_eq!(
                    peer.read(&mut [0])
                        .unwrap(),
                    0
                );
                log.borrow_mut()
                    .push("physical EOF after policy");
                assert_eq!(
                    *log.borrow(),
                    [
                        "EOF without status leaves waiter and endpoint retained",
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
                // The continued waiter stays queued until the queue runs; drop requires an empty queue.
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 0);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given repeated pane PIDs and waiting clients, when a reap precedes PTY teardown,
        /// then only indexed first matches receive raw status and wait completion before deferred exit notifications.
        #[test]
        fn reap_first_records_first_matches_and_finishes_wait_before_queued_server_destroy_notifies() {
            run_role(|| async {
                // Given
                let owner = crate::app::core::test_support::test_core();
                let core = owner.shared_state();
                let clients = core.client_borrow();
                let mux = core.mux_borrow();
                let mut selected = Vec::new();
                let mut ignored = Vec::new();
                for id in [2, 1] {
                    let (window, first, second) = crate::app::test_support::split_window(&core, 81, 24);
                    mux.with_registry_and_pane_process_mut(|registry, processes| {
                        crate::mux::test_support::model_registry::detach_window_index(registry, window);
                        crate::mux::test_support::window::bind(
                            registry
                                .window_mut(window)
                                .unwrap(),
                            WindowId::new(id),
                            window,
                        );
                        assert_eq!(
                            crate::mux::test_support::model_registry::index_window(registry, window),
                            None
                        );
                        for key in [first, second] {
                            let pane = registry
                                .pane_mut(key)
                                .unwrap();
                            processes
                                .get_mut(key)
                                .unwrap()
                                .process_mut()
                                .set_pid(4242);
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
                for &key in &selected {
                    let client = register_test_client(&core, b"reap-waiter");
                    let wait = clients
                        .admission()
                        .append(
                            Some(client),
                            crate::command::test_support::waiting_command(core.client_borrow()),
                        );
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                    assert_eq!(
                        clients
                            .queue()
                            .running(crate::queue::QueueOwner::Client(client)),
                        None
                    );
                    mux.with_pane_process_mut(key, |record| {
                        record
                            .process_mut()
                            .set_wait_item(Some(wait))
                    })
                    .unwrap();
                    waiters.push((key, client, wait));
                }
                let log = Rc::new(RefCell::new(Vec::new()));
                let callback_log = Rc::clone(&log);
                let callback_waiters = waiters.clone();
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    b"pane-died",
                    probe::sink(move |event| {
                        let server = event.server();
                        let clients = server.clients();
                        let mux = server.mux();
                        let key = event
                            .data()
                            .pane_key(b"pane")
                            .unwrap();
                        let (_, client, wait) = callback_waiters
                            .iter()
                            .find(|(pane, _, _)| *pane == key)
                            .unwrap();
                        assert_eq!(
                            clients
                                .queue()
                                .running(crate::queue::QueueOwner::Client(*client)),
                            Some(*wait)
                        );
                        mux.with_registry_and_pane_process(|registry, processes| {
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            assert_eq!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .process()
                                    .exit_status(),
                                23 << 8
                            );
                            assert!(
                                pane.flags()
                                    .contains(
                                        PaneFlags::EXITED | PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN
                                    )
                            );
                            assert!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                                    .endpoint()
                                    .is_none()
                            );
                        });
                        callback_log
                            .borrow_mut()
                            .push("PaneDied observes completed wait and raw status");
                    }),
                );
                assert_eq!(
                    mux.with_registry_and_pane_process(|registry, processes| ServerChildren::new(
                        registry, processes
                    )
                    .panes(4242, true)),
                    [selected[1], selected[0]]
                );

                // When
                server_child_exited(&core, 4242, 23 << 8, &mut driver.io_context());

                // Then: the return boundary exposes these facts, not an independent callback for each write.
                assert!(
                    log.borrow()
                        .is_empty(),
                    "reap only queues policy, it does not notify synchronously"
                );
                for &(key, client, wait) in waiters
                    .iter()
                    .rev()
                {
                    mux.with_registry_and_pane_process_mut(|registry, processes| {
                        let pane = registry
                            .pane_mut(key)
                            .unwrap();
                        let process = processes
                            .get_mut(key)
                            .unwrap()
                            .process_mut();
                        assert_eq!(process.exit_status(), 23 << 8);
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
                            process
                                .take_wait_item()
                                .is_none()
                        );
                        assert!(!process.editor_pending());
                        let wait_item = process.wait_item();
                        let editor_pending = process.editor_pending();
                        assert!(
                            pane.is_destroy_ready(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io(),
                                wait_item,
                                editor_pending
                            )
                        );
                    });
                    assert!(Panes::new(mux).respawn_needs_close(key));
                    assert_eq!(
                        clients
                            .queue()
                            .running(crate::queue::QueueOwner::Client(client)),
                        Some(wait)
                    );
                    clients.with_clients(|clients| {
                        assert!(matches!(
                            clients
                                .client(client)
                                .unwrap()
                                .exit_reply(),
                            crate::client::ExitReply::Exit {
                                status: 23,
                                ..
                            }
                        ))
                    });
                    log.borrow_mut()
                        .push(if key == selected[1] {
                            "window 1 raw status and wait ready; ServerDestroy pending"
                        } else {
                            "window 2 raw status and wait ready; ServerDestroy pending"
                        });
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
                log.borrow_mut()
                    .push("later matches untouched");
                crate::command::pane_lifecycle::dispatch_lifecycle(
                    core.command_borrow(),
                    &mut driver.io_context(),
                );
                assert_eq!(
                    *log.borrow(),
                    [
                        "window 1 raw status and wait ready; ServerDestroy pending",
                        "window 2 raw status and wait ready; ServerDestroy pending",
                        "later matches untouched",
                        "PaneDied observes completed wait and raw status",
                        "PaneDied observes completed wait and raw status"
                    ]
                );
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
                // Continued waiters stay queued until each client queue runs; drop requires empty queues.
                for &(_, client, _) in &waiters {
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    mod maintenance {
        use super::super::*;
        use crate::app::test_support::clients::register_test_client;
        use crate::client::{ClientView, ExitReply};
        use crate::deadline::{DeadlineKind, DeadlineOwner};
        use bstr::BString;

        /// Given an idle root, when its tidy deadline fires, then maintenance rearms only that root.
        #[test]
        fn tidy_rearms_the_root_local_deadline() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let other = crate::app::core::test_support::test_core();

            // When
            server_handle_tidy_due(&core);

            // Then
            assert!(
                core.mux_borrow()
                    .deadlines()
                    .is_armed(DeadlineOwner::Role, DeadlineKind::ServerTidy)
            );
            assert!(
                !other
                    .mux_borrow()
                    .deadlines()
                    .is_armed(DeadlineOwner::Role, DeadlineKind::ServerTidy)
            );
        }

        /// Given an active unattached client, when shutdown starts, then it gets the shutdown exit kind.
        #[test]
        fn shutdown_requests_the_shutdown_exit_kind() {
            // Given
            let core = crate::app::core::test_support::test_core();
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
            crate::app::driver::run_role(|| async {
                let root = crate::app::core::test_support::test_core();
                let core = root.shared_state();
                let clients = core.client_borrow();
                crate::command::test_support::initialize_options(core.mux_borrow());
                let mut driver = RoleDriver::start(root).unwrap();
                let mut keys = Vec::new();
                let mut peers = Vec::new();
                for suspended in [false, true] {
                    let (socket, peer) = std::os::unix::net::UnixStream::pair().unwrap();
                    let key = crate::app::test_support::connect_client(&core, &mut driver, socket.into());
                    let term = crate::server::test_support::client_terminal::create_term(
                        core.server_borrow(),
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
                let (mut io, peers) = driver.io_context_and_peers();
                crate::connection::dispatch(core.command_borrow(), keys[0], None, peers, io.process_io());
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
        use super::super::*;
        use crate::platform::log::{log_add_level, log_close, log_open};
        use nix::sys::signal::{Signal, kill};
        use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
        use nix::unistd::Pid;
        use std::os::unix::process::CommandExt;
        use std::process::Command;

        /// Given a retained pane, when its child exits, then the raw status and exit flags reach the pane.
        #[test]
        fn retained_pane_records_the_child_exit_before_remain_on_exit() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let (_, key, _) = crate::app::test_support::split_window(&core, 81, 24);
            core.mux_borrow()
                .with_pane_process_mut(key, |record| {
                    record
                        .process_mut()
                        .set_pid(12345)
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
            let mut driver = RoleDriver::start(core).unwrap();

            // When
            server_child_exited(&root, 12345, 23 << 8, &mut driver.io_context());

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
                            .contains(
                                crate::mux::window::PaneFlags::STATUSREADY
                                    | crate::mux::window::PaneFlags::EXITED
                            ),
                        "exit flags {:?}",
                        pane.flags()
                    );
                });
        }

        /// Given an unrelated child's stop and exit, when drained, then both events cross process-group boundaries.
        #[test]
        fn any_child_wait_consumes_stops_and_exits_without_blocking() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = RoleDriver::start(owner).unwrap();
            let mut command = Command::new("/bin/sh");
            command
                .args(["-c", "kill -STOP $$; exit 23"])
                .process_group(0);
            let mut child = command
                .spawn()
                .unwrap();
            let pid = Pid::from_raw(child.id() as i32);
            let wait_pid = rustix::process::Pid::from_raw(pid.as_raw()).unwrap();
            let options = rustix::process::WaitIdOptions::STOPPED | rustix::process::WaitIdOptions::NOWAIT;
            rustix::process::waitid(rustix::process::WaitId::Pid(wait_pid), options).unwrap();
            // When
            server_child_signal(&core, &mut driver.io_context());
            // Then
            assert_eq!(
                waitpid(pid, Some(WaitPidFlag::WNOHANG | WaitPidFlag::WUNTRACED)),
                Ok(WaitStatus::StillAlive),
                "stop event was not drained"
            );
            // When
            kill(pid, Signal::SIGCONT).unwrap();
            let options = rustix::process::WaitIdOptions::EXITED | rustix::process::WaitIdOptions::NOWAIT;
            rustix::process::waitid(rustix::process::WaitId::Pid(wait_pid), options).unwrap();
            server_child_signal(&core, &mut driver.io_context());
            server_child_signal(&core, &mut driver.io_context());
            // Then
            assert_eq!(
                child
                    .try_wait()
                    .unwrap_err()
                    .raw_os_error(),
                Some(rustix::io::Errno::CHILD.raw_os_error()),
                "exit event was not reaped"
            );
        }

        /// Given delivered signals, when logged, then their names and the role transitions stay intact.
        #[test]
        fn signal_logs_name_the_signals() {
            use soma_test_harness::{child_log, new_run_root, run_child};
            // Given
            let root = new_run_root("server-signals");
            // When
            let output = run_child(
                &root,
                "SOMA_SERVER_SIGNAL_CHILD",
                "app::role::server::tests::child_signals::signal_log_child",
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
            std::fs::remove_dir_all(root).unwrap();
        }

        /// A child owns the process logger so no other test's destination or signal state changes.
        #[test]
        fn signal_log_child() {
            if std::env::var_os("SOMA_SERVER_SIGNAL_CHILD").is_none() {
                return;
            }
            log_add_level();
            log_open(b"signals");
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = RoleDriver::start(owner).unwrap();
            server_signal(&core, Signal::SIGUSR1 as i32, driver.io_state());
            let state = core
                .server_borrow()
                .state();
            assert!(
                state
                    .listener_rebuild_requested()
                    .get()
            );
            server_signal(&core, Signal::SIGCHLD as i32, driver.io_state());
            log_close();
        }
    }

    mod client_snapshots {
        use super::super::*;
        use crate::client::test_support::{client, client_registry};

        /// Given a client snapshot, when an owner is detached and another accepted, then traversal
        /// keeps acceptance order, skips the detached key and defers the new client to the next snapshot.
        #[test]
        fn detached_and_new_clients_do_not_change_the_current_snapshot() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let clients = core.client_borrow();
            let insert =
                || clients.with_clients_mut(|clients| client_registry::insert_client(clients, client::empty()));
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
            // Given
            let first = crate::app::core::test_support::test_core();
            let second = CoreState::new();
            // When
            first
                .client_borrow()
                .with_clients_mut(|clients| client_registry::insert_client(clients, client::empty()));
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
        use crate::app::test_support::split_window;
        use crate::command::test_support::{initialize_options, insert_session, link_window};

        #[test]
        fn linked_window_mark_survives_other_unlink_but_not_its_own_link() {
            let core = crate::app::core::test_support::test_core();
            let mux_pack = core.mux_borrow();
            let (first, second) = mux_pack.with_registry_mut(|registry| {
                (insert_session(registry, b"marked", 0, 0), insert_session(registry, b"linked", 0, 0))
            });
            let link = link_window(core.server_borrow(), first, 3, b"shared");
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
            let other = crate::server::session_links::attach(core.server_borrow(), second, window, 7).unwrap();
            let mux = mux_pack.mux();
            mux.set_marked(Some(first), Some(link), Some(pane));
            assert!(mux.has_valid_mark());
            assert!(mux.is_marked(Some(first), Some(link), Some(pane)));
            assert!(!mux.is_marked(Some(second), Some(other), Some(pane)));

            crate::server::window_lifecycle::remove_link(core.server_borrow(), other, None);
            assert!(mux.has_valid_mark(), "unlinking another session invalidated the mark");
            assert_eq!(
                mux.marked()
                    .winlink_key(),
                Some(link)
            );

            let replacement =
                crate::server::session_links::attach(core.server_borrow(), second, window, 7).unwrap();
            crate::server::window_lifecycle::remove_link(core.server_borrow(), link, None);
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
            for kill_marked in [false, true] {
                let core = crate::app::core::test_support::test_core();
                initialize_options(core.mux_borrow());
                let session = core
                    .mux_borrow()
                    .with_registry_mut(|registry| insert_session(registry, b"panes", 0, 0));
                let (window, first, second) = split_window(&core, 81, 24);
                let link =
                    crate::server::session_links::attach(core.server_borrow(), session, window, 3).unwrap();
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
        use super::super::*;
        use crate::kernel::error::{Error, ServerError};
        use bstr::BString;

        /// Given OS and non-OS failures, when fatal diagnostics select their error, then the old fallback remains.
        #[test]
        fn io_failures_keep_os_codes_and_invalid_argument_fallback() {
            // Given
            for (error, expected) in
                [(std::io::Error::from_raw_os_error(13), 13), (std::io::Error::other("not an OS error"), 22)]
            {
                // When / Then
                assert_eq!(fatal_io_error(error).raw_os_error(), Some(expected));
            }
        }

        /// Given an overlong socket path, when creating a listener, then its raw path survives the error.
        #[test]
        fn oversized_paths_are_rejected_without_a_listener() {
            // Given
            let core = crate::app::core::test_support::test_core();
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
            // Given
            let path = b"socket-\xff";
            // When
            let error = Error::from(ServerError::SocketCreate {
                path: BString::from(path.as_slice()),
                source: rustix::io::Errno::NAMETOOLONG.into(),
            });
            // Then
            assert_eq!(error.message(), b"error creating socket-\xff (File name too long)");
        }

        /// Given a symlink loop, when its socket error is formatted, then libc wording and raw bytes survive.
        #[test]
        fn symlink_loop_keeps_libc_wording() {
            // Given
            let path = b"socket-\xff";
            // When
            let error = Error::from(ServerError::SocketCreate {
                path: BString::from(path.as_slice()),
                source: rustix::io::Errno::LOOP.into(),
            });
            // Then
            assert_eq!(error.message(), b"error creating socket-\xff (Too many levels of symbolic links)");
        }
    }

    pub(crate) mod message {
        //! The shared message-log fixture and the guard for the process-global options it touches.
        //!
        //! The log belongs to the role root; each fixture builds a fresh root (empty log,
        //! counter at 0) and takes [`LOG_LOCK`]. The log's own behaviour tests live with the store.
        use std::sync::{Mutex, MutexGuard};

        use crate::config::options::OptionDef;

        use super::super::*;

        static LOG_LOCK: Mutex<()> = Mutex::new(());

        /// Exclusive use of the process-global options maps exercised by this fixture.
        /// Other in-process tests that create options must use this same guard.
        pub(crate) fn global_options_guard() -> MutexGuard<'static, ()> {
            LOG_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        }

        /// A fresh message log (empty, counting from 0) with `message-limit` set, under
        /// the options guard. A poisoned lock would only hide the failure that
        /// poisoned it, so the guard is taken either way.
        ///
        /// Every sink that records a server message needs this same exclusive setup, so
        /// tests for those sinks take it from here rather than installing a second copy
        /// of the process-wide server options.
        pub(crate) struct MessageFixture {
            _guard: MutexGuard<'static, ()>,
            _core: CoreOwner,
        }

        impl MessageFixture {
            /// Lends the fixture's role owner; callers needing a weak root downgrade `shared_state()`.
            pub(crate) fn core(&self) -> &CoreOwner {
                &self._core
            }

            /// A fresh role root, whose log is empty and numbers from 0, with `message-limit` set.
            pub(crate) fn new(limit: i64) -> Self {
                let guard = global_options_guard();
                let core = crate::app::core::test_support::test_core();

                let definition = OptionDef::find(b"message-limit").expect("message-limit is a known option");
                {
                    let globals = core
                        .mux_borrow()
                        .globals();
                    let mut options = globals
                        .global_options()
                        .borrow_mut();
                    options.set_default(definition, None);
                }

                let log = Self {
                    _guard: guard,
                    _core: core,
                };
                log.set_limit(limit);
                log
            }

            pub(crate) fn set_limit(&self, limit: i64) {
                let globals = self
                    ._core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_number(b"message-limit", limit);
            }
        }
    }
}
