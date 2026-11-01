#![allow(unsafe_code, reason = "audited OS boundary; every unsafe block carries `// SAFETY:`")]

use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener as StdUnixListener;
use std::{io, process, time as std_time};

use jiff::Timestamp;
use rustix::io as rustix_io;
use rustix::process::{Pid, Signal, WaitOptions, kill_process, kill_process_group, wait};
use soma_client::lifecycle::create_client_from_fd;
use soma_command::queue::queues::cmdq_next;
use soma_config::options::option_owner::OptionOwner;
use soma_config::widths::update_widths;
use soma_control::control_clients::ControlClients;
use soma_control::transport::control_transport;
use soma_emulator::keys::input_key_build;
use soma_events::events::Events;
use soma_handlers::key::bind::key_bindings_init;
use soma_handlers::pane_lifecycle;
use soma_interaction::spawn;
use soma_kernel::client_flags::ClientFlags;
use soma_kernel::error;
use soma_kernel::error::{Error, Message, ServerError};
use soma_kernel::model_key::ClientKey;
use soma_platform::log::logger::log_get_level;
use soma_platform::stdio::write_stderr;
use soma_process::job_registry::{job_check_died, job_still_running};
use soma_process::process::{DaemonFork, Process, proc_clear_signals, proc_fork_and_daemon};
use soma_resource_probe::recorder::imp;
use soma_runtime::bootstrap_signals::BootstrapSignals;
use soma_runtime::flow::resource_flow_producer::ResourceFlowProducer;
use soma_runtime::flow::write_protocol::ResourceEpoch;
use soma_runtime::identity::ResourceId;
use soma_runtime::io_resources::io_resources::{IoTaskKind, TaskMetadata, UnregisteredResource};
use soma_runtime::io_resources::lifecycle::{QuiesceIntent, QuiesceOutcome, ResourceLifecycle};
#[cfg(feature = "usdt-probes")]
use soma_runtime::trace;
use soma_server::acl::server_acl::ServerAcl;
use soma_server::client_loop::server_client_loop;
use soma_server::server_actions::ServerActions;
use soma_server::server_borrow::ServerBorrow;
use soma_server::server_children::ServerChildren;
use soma_server::server_socket::ServerSocket;
use soma_server::{client_lifecycle, pane_editor, pane_wait, server_io, wait_release};
use soma_tmux_ipc::message_type;
use soma_tmux_transport::accepted_input::run_listener;
use soma_tmux_transport::listener::{SocketAccess, create_listener};
use soma_tty::client_tty::tty_client::tty_create_log;
use soma_ui::prompt::history_view::PromptHistoryView;
use tokio::net::UnixListener;
use tokio::sync::watch;
use tokio::{task, time};

use crate::core::CoreState;
use crate::core_owner::CoreOwner;
use crate::driver::{IoState, RoleDriver, run_role};
#[cfg(feature = "usdt-probes")]
use crate::role;
use crate::role::client::server_lock::ServerLock;
use crate::{driver, resource_census};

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
            soma_platform::fatal!(fatal_io_error(error), "set listener nonblocking");
        }
        let listener = match UnixListener::from_std(listener) {
            Ok(listener) => listener,
            Err(error) => soma_platform::fatal!(fatal_io_error(error), "register server listener"),
        };
        let (resource, source, lease, data) = {
            let state = driver.io_state();
            let mut context = state.context();
            let io = context.io();
            let resource = io
                .resources_mut()
                .try_register(UnregisteredResource::listener(listener))
                .unwrap_or_else(|_| soma_platform::fatal!(io::Error::last_os_error(), "register listener root"));
            let source = io
                .resources()
                .source(resource)
                .expect("listener has no epoch");
            let lease = io
                .resources()
                .try_lease_transport(resource)
                .unwrap_or_else(|_| soma_platform::fatal!(io::Error::last_os_error(), "lease listener root"));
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
            .unwrap_or_else(|_| soma_platform::fatal!(io::Error::last_os_error(), "spawn listener task"));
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
            soma_platform::fatal!(io::Error::last_os_error(), "server listener task failed");
        }
        let server = core.server_borrow();
        self.rebuild_if_requested(server, driver);
        let active_source = self
            .active
            .as_ref()
            .map(|(_, source, _)| *source);
        let mut accepted_count = 0;
        while accepted_count < driver::PEER_DISPATCH_QUANTUM {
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
            let client_key = client_lifecycle::create(server, accepted.connection, peers, io.process_io());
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
        soma_platform::fatal!(fatal_io_error(error), "creating Tokio server runtime failed");
    }
    process::exit(0);
}

/// Makes a client of a connected socket the way the server adopts its starting client's (`server_start()` handing
/// the fork's socket to `server_client_create()`), with the server's presentation setup; tests connect clients the same way.
pub(crate) fn adopt_client_socket(core: &CoreState, driver: &mut RoleDriver, fd: OwnedFd) -> ClientKey {
    let (mut io, peers) = driver.io_context_and_peers();
    let key = create_client_from_fd(core.client_borrow(), fd, peers, io.process_io());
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
        Err(error) => soma_platform::fatal!(fatal_io_error(error), "starting Tokio server backend failed"),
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
        soma_platform::fatal!(fatal_io_error(error), "restoring Tokio server signals failed");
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
            server_loop(core_state, driver)
        })
        .await
    {
        soma_platform::fatal!(fatal_io_error(error), "Tokio server role loop failed");
    }
    // Step 4: stop admission, close owners, flush peers and join tasks before dropping either root hold.
    listener.cancel(&mut driver);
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
        soma_platform::fatal!(fatal_io_error(error), "closing server file and format owners failed");
    }
    let deferred_deadline = time::Instant::now() + std_time::Duration::from_secs(5);
    while driver.has_deferred_frees() {
        driver.dispatch_deferred_frees();
        if time::Instant::now() >= deferred_deadline {
            soma_platform::fatal!(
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
        soma_platform::fatal!(fatal_io_error(error), "flushing Tokio server role failed");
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
        soma_platform::fatal!(fatal_io_error(error), "joining Tokio server tasks failed");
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
    pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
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
    pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
    control_transport::control_lifecycle_dispatch(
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
    wait_release::flush(state.server_borrow());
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
    use crate::role::signal as role_signal;

    let signal = Signal::from_named_raw(signal).expect("driver delivers standard signals");
    soma_platform::log_debug!("server_signal: {}", role_signal::name(signal));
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
        let (pid, status) = match wait(WaitOptions::NOHANG | WaitOptions::UNTRACED) {
            Ok(Some(child)) => child,
            Ok(None) | Err(rustix_io::Errno::CHILD) => return,
            Err(error) => soma_platform::fatal!(error, "waitpid failed"),
        };
        let raw_pid = pid.as_raw_pid();
        let pid = u32::try_from(raw_pid).expect("wait returned a child pid");
        let status = status.as_raw();
        if status & 0xff == 0x7f {
            server_child_stopped(core, pid, raw_pid, status, io);
        } else if status & 0x7f == 0
            // C `WIFSIGNALED`: truncate to i8 so bit 7 of the 7-bit status becomes the sign.
            || ((status & 0x7f) + 1) as i8 as i32 >> 1 > 0
        {
            server_child_exited(core, pid, raw_pid, status, io);
        }
    }
}
/// Applies a reaped PID's raw wait status to matching panes before reporting it to the job registry.
/// Port of `server_child_exited()`: records exit flags, finishes pane wait/editor work, then destroys
/// panes only when their lifecycle is ready. PID matching does not transfer descriptor ownership.
fn server_child_exited(core: &CoreState, pid: u32, raw_pid: i32, status: i32, io: &mut server_io::ServerIo<'_>) {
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
        soma_platform::log_debug!("%{} exited", id.get());
        pane_wait::finish_wait(core.server_borrow(), key);
        if let Some(delivery) = pane_editor::finish_editor(core.server_borrow(), key) {
            spawn::editor::deliver_editor(core.command_borrow(), delivery);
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
        raw_pid,
        status,
    );
}
/// Handles a stopped child's raw wait status without marking it exited or reaped.
/// Port of `server_child_stopped()`: TTIN/TTOU stops are ignored; other matching pane groups receive
/// CONT with a PID fallback on failure, then the job registry receives the same stop status.
fn server_child_stopped(
    core: &CoreState,
    pid: u32,
    raw_pid: i32,
    status: i32,
    io: &mut server_io::ServerIo<'_>,
) {
    let stop_signal = (status & 0xff00) >> 8;
    if matches!(Signal::from_named_raw(stop_signal), Some(Signal::TTIN | Signal::TTOU)) {
        return;
    }
    let panes = core
        .mux_borrow()
        .with_registry_and_pane_process(|registry, processes| {
            ServerChildren::new(registry, processes).panes(pid, false)
        });
    let pid = Pid::from_raw(raw_pid).expect("a reaped child has a positive pid");
    for _ in panes {
        if kill_process_group(pid, Signal::CONT).is_err() {
            let _ = kill_process(pid, Signal::CONT);
        }
    }
    job_check_died(
        io.process_io()
            .jobs_mut(),
        raw_pid,
        status,
    );
}

#[cfg(test)]
pub(crate) mod tests {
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
        use soma_command::queue::executor::Executor;
        use soma_command::queue::queues::cmdq_next;
        use soma_config::options::option_owner::OptionOwner;
        use soma_interaction::continuations;
        use soma_interaction::prompt::dispatch;
        use soma_kernel::queue_item::QueueFlow;
        use soma_language::command_id::CommandId;
        use soma_server::server_borrow::ServerBorrow;
        use soma_server::wait_release;

        use crate::core::CoreState;

        /// `wait-for` stands in as a command that waits until its item is continued, as a pane status waiter is
        /// (the real clientless `wait-for` refuses to wait). These scenes queue no other command or file transfer.
        static WAITING: Executor = Executor::new(
            |id, _, _| match id {
                CommandId::WaitFor => Ok(QueueFlow::Wait),
                _ => panic!("the teardown test table binds no handler for {id:?}"),
            },
            continuations::dispatch,
            |_, _, _| panic!("the teardown test table binds no file callback"),
            dispatch::deliver,
        );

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
            use soma_kernel::queue_item::QueueItemId;
            use soma_mux::window::flags::PaneFlags;
            use soma_mux::window::panes::Panes;
            use soma_queue::queue_item_batch::cmdq_get_command;
            use soma_queue::queue_owner::QueueOwner;
            use soma_runtime::io_terminal::StreamTerminalCause;
            use soma_runtime::native_endpoint::native_endpoint::{EndpointEvent, NativeEndpoint};
            use soma_server::event_dispatch::{self, SinkExecutor};
            use soma_server::pane_endpoint;

            use crate::core::test_support::tables_core;
            use crate::driver::{RoleDriver, run_role};
            use crate::role::server::server_child_exited;
            use crate::test_fixtures as app_test_support;
            use crate::test_fixtures::parser;

            fn observe(server: ServerBorrow<'_>, notification: &Notification, wait: QueueItemId) {
                let key = notification
                    .data()
                    .pane_key(b"pane")
                    .unwrap();
                assert_eq!(
                    server
                        .clients()
                        .queue()
                        .running(QueueOwner::Global),
                    Some(wait)
                );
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
                                .endpoint()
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
                        .get_mut(key)
                        .unwrap()
                        .io_mut()
                        .install_endpoint(NativeEndpoint::create(pty.into(), true, true));
                });
                let mut driver = RoleDriver::start(owner).unwrap();
                let command = parser::parse(core.command_borrow(), b"wait-for reap", None).unwrap();
                let wait = clients
                    .admission()
                    .append(None, cmdq_get_command(command, None));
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
                let sink = Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(b"pane-died", SinkKind::WaitFor(wait));

                // When: deliver the existing terminal-event contract; real EOF servicing is pinned in panes tests.
                pane_endpoint::window_pane_endpoint_event(
                    core.server_borrow(),
                    key,
                    source,
                    &EndpointEvent::Terminal {
                        cause: StreamTerminalCause::Eof,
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
                pane_lifecycle::dispatch_lifecycle(core.command_borrow(), &mut driver.io_context());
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
                        .running(QueueOwner::Global),
                    None
                );
                assert!(trace(&core).is_empty());
                record(core.server_borrow(), "EOF without status leaves waiter and endpoint retained");
                server_child_exited(&core, 4242, 4242, 31 << 8, &mut driver.io_context());

                // Then
                assert_eq!(
                    clients
                        .queue()
                        .running(QueueOwner::Global),
                    Some(wait)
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
                wait_release::flush(core.server_borrow());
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
            use soma_client::exit_reply::ExitReply;
            use soma_events::event_registry::SinkKind;
            use soma_events::events::Events;
            use soma_events::payload::notification::Notification;
            use soma_handlers::pane_lifecycle;
            use soma_kernel::queue_item::QueueItemId;
            use soma_kernel::target::ResolvedTarget;
            use soma_mux::window::flags::PaneFlags;
            use soma_mux::window::panes::Panes;
            use soma_queue::queue_item_batch::cmdq_get_command;
            use soma_queue::queue_owner::QueueOwner;
            use soma_server::event_dispatch::{self, SinkExecutor};
            use soma_server::server_children::ServerChildren;

            use crate::core::test_support::tables_core;
            use crate::driver::{RoleDriver, run_role};
            use crate::role::server::server_child_exited;
            use crate::test_fixtures as app_test_support;
            use crate::test_fixtures::clients::register_test_client;
            use crate::test_fixtures::parser;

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
                assert_eq!(queue.running(QueueOwner::Client(client)), Some(wait));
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
                                .endpoint()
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
                                .get_mut(key)
                                .unwrap()
                                .process_mut()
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
                    let command = parser::parse(core.command_borrow(), b"wait-for reap", None).unwrap();
                    let wait = clients
                        .admission()
                        .append(Some(client), cmdq_get_command(command, None));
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
                    assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 0);
                    assert_eq!(
                        clients
                            .queue()
                            .running(QueueOwner::Client(client)),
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
                assert_eq!(
                    mux.with_registry_and_pane_process(|registry, processes| ServerChildren::new(
                        registry, processes
                    )
                    .panes(4242, true)),
                    [selected[1], selected[0]]
                );

                // When
                server_child_exited(&core, 4242, 4242, 23 << 8, &mut driver.io_context());

                // Then: the return boundary exposes these facts, not an independent callback for each write.
                assert!(trace(&core).is_empty(), "reap only queues policy, it does not notify synchronously");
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
                            .running(QueueOwner::Client(client)),
                        Some(wait)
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
                // Continued waiters stay queued until each client queue runs; drop requires empty queues.
                wait_release::flush(core.server_borrow());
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
        use bstr::BString;
        use soma_client::client_view::ClientView;
        use soma_client::exit_reply::ExitReply;
        use soma_deadline::deadline_kind::DeadlineKind;
        use soma_deadline::deadline_owner::DeadlineOwner;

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
                let (mut io, peers) = driver.io_context_and_peers();
                connection::dispatch::dispatch(core.command_borrow(), keys[0], None, peers, io.process_io());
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

        use soma_platform::log::logger::{log_add_level, log_close, log_open};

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
            let mut driver = RoleDriver::start(core).unwrap();

            // When
            server_child_exited(&root, 12345, 12345, 23 << 8, &mut driver.io_context());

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
            use rustix::process::WaitId;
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
            kill_process(pid, Signal::CONT).unwrap();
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
        use soma_kernel::error::{Error, ServerError};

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
