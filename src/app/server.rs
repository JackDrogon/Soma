#![allow(unsafe_code)]

use crate::app::server_acl::{ServerAcl, ServerAclMap};
use crate::app::server_actions::ServerActions;
use crate::app::server_children::ServerChildren;
use crate::app::server_client::create_client_from_fd;
use crate::app::server_client::{ClientTtyEvents, create_client, server_client_loop, server_client_lost};
use crate::app::server_sessions::ServerSessions;
use crate::app::server_socket::ServerSocket;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state};
use crate::command::cmd_queue::cmdq_next;
use crate::mux::model::{ClientKey, PaneKey, SessionKey, WinLinkKey};
use crate::mux::spawn::spawn_editor_finish;
use crate::mux::window::{window_pane_destroy_ready, window_pane_wait_finish};
use bstr::BString;
use nix::errno::Errno;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener as StdUnixListener;
use std::ptr::{self, NonNull};
use tokio::net::UnixListener;
use tokio::sync::watch;

use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};

use crate::app::client::ServerLock;
use crate::app::core::{CoreOwner, CoreState};
use crate::app::driver::{RoleDriver, run_role};
use crate::app::endpoint::endpoint_dispatch;
use crate::app::file::file_dispatch;
use crate::control::control_dispatch;
use crate::events::Events;
use crate::format::{format_job_dispatch, format_tidy_jobs};
use crate::ipc::transport::run_listener;
use crate::process::job::{job_check_died, job_dispatch, job_request_dispatch, job_still_running};
use crate::process::proc::Process;
use crate::process::proc::{DaemonFork, proc_clear_signals, proc_fork_and_daemon, proc_loop, proc_shutdown};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{
    IoTaskKind, ModelLink, QuiesceIntent, ResourceLifecycle, TaskMetadata, UnregisteredResource,
};

use crate::app::log::{LogBytes, log_get_level};
use crate::app::tmux::{c_bytes, get_timer};
use crate::config::key_bindings::key_bindings_init;
use crate::config::options::{OptionOwner, number as option_number};
pub use crate::platform::libc_bindings::{
    SIGCHLD, SIGINT, SIGTERM, SIGTTIN, SIGTTOU, SIGUSR1, SIGUSR2, WAIT_ANY, WNOHANG, WUNTRACED, timeval,
};
use crate::platform::libc_bindings::{exit, gettimeofday, malloc_trim, strsignal, time, waitpid};
use crate::platform::libc_str::strerror;
use crate::platform::write_stderr;
use crate::terminal::input_keys::input_key_build;
use crate::terminal::tty::tty_create_log;
use crate::terminal::utf8::utf8_update_width_cache;

/// One message the server kept for `show-messages`.
///
/// The text ends at the first NUL, as the C string readers did; the number and
/// timestamp are the other two fields `show-messages` exposes.
#[derive(Clone)]
pub(crate) struct MessageEntry {
    pub(crate) text: BString,
    pub(crate) number: u32,
    pub(crate) time: timeval,
}
pub use crate::platform::libc_bindings::NULL;

/// Iterates clients in accept order, rechecking activity after each caller's side effects.
pub(crate) fn active_client_keys(core: &CoreState) -> impl Iterator<Item = ClientKey> + '_ {
    let keys = core.with_registry(|registry| registry.client_keys());
    keys.into_iter()
        .filter(|key| {
            core.with_registry(|registry| {
                registry
                    .active_client(*key)
                    .is_some()
            })
        })
}

struct ServerMessages {
    entries: VecDeque<MessageEntry>,
    next: u32,
}

/// Mutable state owned by one server role root.
pub(crate) struct ServerState {
    process: RefCell<Option<Box<Process>>>,
    client_flags: Cell<crate::app::server_client::ClientFlags>,
    exit_requested: Cell<bool>,
    listener_rebuild_requested: Cell<bool>,
    marked_pane: Cell<FindState>,
    acl_entries: RefCell<ServerAclMap>,
    messages: RefCell<ServerMessages>,
    current_time: Cell<i64>,
    socket_attached: Cell<Option<bool>>,
}

impl ServerState {
    pub(crate) fn new() -> Self {
        Self {
            process: RefCell::new(None),
            client_flags: Cell::new(crate::app::server_client::ClientFlags::empty()),
            exit_requested: Cell::new(false),
            listener_rebuild_requested: Cell::new(false),
            marked_pane: Cell::new(FindState::EMPTY),
            acl_entries: RefCell::new(ServerAclMap::default()),
            messages: RefCell::new(ServerMessages {
                entries: VecDeque::new(),
                next: 0,
            }),
            current_time: Cell::new(0),
            socket_attached: Cell::new(None),
        }
    }

    /// The wall-clock seconds sampled at the start of this server turn, or zero before its first turn.
    pub(crate) fn current_time(&self) -> i64 {
        self.current_time
            .get()
    }

    pub(crate) fn process(&self) -> Option<NonNull<Process>> {
        self.process
            .borrow_mut()
            .as_deref_mut()
            .map(NonNull::from)
    }

    /// Whether a role-owned peer process is installed, without exposing its address.
    pub(crate) fn has_process(&self) -> bool {
        self.process
            .borrow()
            .is_some()
    }

    /// Borrows peer state for synchronous operations, never across role dispatch or an await.
    pub(crate) fn with_process<R>(&self, use_process: impl FnOnce(&mut Process) -> R) -> R {
        let mut owner = self
            .process
            .borrow_mut();
        use_process(
            owner
                .as_deref_mut()
                .expect("server process is not installed"),
        )
    }

    pub(crate) fn marked_pane(&self) -> FindState {
        self.marked_pane
            .get()
    }

    pub(crate) fn update_marked_pane(&self, update: impl FnOnce(&mut FindState)) {
        let mut marked = self
            .marked_pane
            .get();
        update(&mut marked);
        self.marked_pane
            .set(marked);
    }

    pub(crate) fn with_acl_entries<R>(&self, use_entries: impl FnOnce(&mut ServerAclMap) -> R) -> R {
        use_entries(
            &mut self
                .acl_entries
                .borrow_mut(),
        )
    }

    /// Commits attachment state before filesystem access, retaining tmux's change-only update rule.
    pub(crate) fn socket_attachment_changed(&self, attached: bool) -> bool {
        self.socket_attached
            .replace(Some(attached))
            != Some(attached)
    }
}

pub(crate) fn marked_pane_state(core: &CoreState) -> FindState {
    core.with_server_state(ServerState::marked_pane)
}

pub(crate) fn update_marked_pane_state(core: &CoreState, update: impl FnOnce(&mut FindState)) {
    core.with_server_state(|state| state.update_marked_pane(update));
}

struct ServerListenerState {
    active: Option<(ResourceId, ResourceEpoch, watch::Sender<bool>)>,
    retired: Vec<ResourceId>,
}

impl ServerListenerState {
    fn empty() -> Self {
        Self {
            active: None,
            retired: Vec::new(),
        }
    }

    /// Transfers the owned socket into the listener task's resource root.
    fn install(&mut self, listener: StdUnixListener, driver: &mut RoleDriver) {
        if let Err(error) = listener.set_nonblocking(true) {
            crate::fatal!(io_errno(&error), "set listener nonblocking");
        }
        let listener = match UnixListener::from_std(listener) {
            Ok(listener) => listener,
            Err(error) => crate::fatal!(io_errno(&error), "register server listener"),
        };
        let (resource, source, lease, accepted, data) = {
            let mut io = driver.io_context();
            let resource = io
                .resources_mut()
                .try_register(UnregisteredResource::listener(listener), ModelLink::Role)
                .unwrap_or_else(|_| crate::fatal!(Errno::last(), "register listener root"));
            let source = io
                .resources()
                .source(resource)
                .expect("listener has no epoch");
            let lease = io
                .resources()
                .try_lease_transport(resource)
                .unwrap_or_else(|_| crate::fatal!(Errno::last(), "lease listener root"));
            (resource, source, lease, io.accepted_input(), io.data_entry())
        };
        let (cancel, cancel_receiver) = watch::channel(false);
        driver
            .try_spawn_io_task(
                TaskMetadata::new(source, IoTaskKind::ListenerAccept),
                run_listener(source, lease, accepted, cancel_receiver, ResourceFlowProducer::new(source, data)),
            )
            .unwrap_or_else(|_| crate::fatal!(Errno::last(), "spawn listener task"));
        if let Some((old_resource, _, old_cancel)) = self
            .active
            .replace((resource, source, cancel))
        {
            old_cancel.send_replace(true);
            let mut io = driver.io_context();
            let _ = io
                .resources_mut()
                .begin_quiesce(old_resource, QuiesceIntent::Close);
            self.retired
                .push(old_resource);
        }
    }

    fn drive(&mut self, core: &CoreState, driver: &mut RoleDriver) {
        if let Some((resource, _, _)) = self
            .active
            .as_ref()
            && matches!(
                driver
                    .io_context()
                    .resources()
                    .lifecycle(*resource),
                Ok(ResourceLifecycle::Faulted(_))
            )
        {
            crate::fatal!(Errno::last(), "server listener task failed");
        }
        let rebuild_requested = core
            .server_state()
            .listener_rebuild_requested
            .replace(false);
        if rebuild_requested {
            let flags = core
                .server_state()
                .client_flags
                .get();
            if let Ok(listener) = ServerSocket::new(core).create_listener(flags) {
                self.install(listener, driver);
                ServerSocket::new(core).update();
            }
        }
        let active_source = self
            .active
            .as_ref()
            .map(|(_, source, _)| *source);
        let mut accepted_count = 0;
        while accepted_count < crate::app::driver::PEER_DISPATCH_QUANTUM {
            let Some(accepted) = driver.take_accepted() else {
                break;
            };
            let exit_requested = core
                .server_state()
                .exit_requested
                .get();
            if Some(accepted.source) != active_source || exit_requested {
                accepted_count += 1;
                continue;
            }
            let client_key = create_client(core, accepted.connection, driver);
            core.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(client_key)
                    .expect("new client disappeared");
                if !ServerAcl::new(core).join(client) {
                    client.exit_message = Some(BString::from(b"access not allowed"));
                    client.retval = 1;
                    client
                        .flags
                        .insert(crate::app::server_client::ClientFlags::EXIT);
                }
            });
            accepted_count += 1;
        }
        self.retired
            .retain(|resource| {
                !matches!(
                    driver
                        .io_context()
                        .resources_mut()
                        .finish_quiesce(*resource),
                    Ok(crate::runtime::io::QuiesceOutcome::Closed)
                )
            });
    }

    fn cancel(&mut self, driver: &mut RoleDriver) {
        if let Some((resource, _, cancel)) = self
            .active
            .take()
        {
            cancel.send_replace(true);
            let _ = driver
                .io_context()
                .resources_mut()
                .begin_quiesce(resource, QuiesceIntent::Close);
            self.retired
                .push(resource);
        }
    }
}
pub fn server_clear_marked(core: &CoreState) {
    update_marked_pane_state(core, |marked| cmd_find_clear_state(marked, FindFlags::empty()));
}
pub fn server_is_marked(
    core: &CoreState,
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    pane: Option<PaneKey>,
) -> i32 {
    if session.is_none() || winlink.is_none() || pane.is_none() {
        return 0;
    }
    let marked = marked_pane_state(core);
    if marked.session_key() != session || marked.winlink_key() != winlink || marked.pane_key() != pane {
        return 0;
    }
    server_check_marked(core)
}
pub fn server_check_marked(core: &CoreState) -> i32 {
    let marked = marked_pane_state(core);
    i32::from(marked.is_valid(core))
}
fn io_errno(error: &std::io::Error) -> Errno {
    match error.raw_os_error() {
        Some(raw) => Errno::from_raw(raw),
        None => Errno::EINVAL,
    }
}

pub(super) fn server_socket_error(socket_path: &[u8], error: Errno) -> BString {
    let message = match try_build_bytes(|message| {
        message.bytes(b"error creating ");
        message.bytes(socket_path);
        message.bytes(b" (");
        message.bytes(&strerror(error as i32));
        message.bytes(b")");
    }) {
        Ok(message) => message,
        Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
    };
    BString::from(message)
}

fn server_arm_tidy(core: &CoreState) {
    use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};
    let order = core
        .role_deadline_order(DeadlineKind::ServerTidy)
        .unwrap_or_else(|_| crate::fatal!(Errno::last(), "deadline order exhausted"));
    core.try_arm(
        DeadlineOwner::Role,
        DeadlineKind::ServerTidy,
        order,
        tokio::time::Instant::now() + std::time::Duration::from_secs(3600),
    )
    .unwrap_or_else(|_| crate::fatal!(Errno::last(), "out of memory"));
}

/// Tidies jobs before trimming the allocator and rearming the next maintenance deadline.
pub(crate) fn server_handle_tidy_due(core: &CoreState) {
    let started = get_timer();
    format_tidy_jobs(core);
    // SAFETY: trimming libc's allocator has no pointer arguments or outstanding application borrow.
    unsafe { malloc_trim(0) };
    crate::log_debug!(
        "server_tidy_event: took {} milliseconds",
        // Wraps like C: a stepped-back clock subtracts modulo 2^64.
        get_timer().wrapping_sub(started),
    );
    server_arm_tidy(core);
}
impl ServerState {
    /// Starts the server before the client runtime exists, transferring the child-side startup resources.
    pub(crate) fn start(
        mut core: CoreOwner,
        flags: crate::app::server_client::ClientFlags,
        lock: Option<ServerLock>,
    ) -> (OwnedFd, CoreOwner) {
        // SAFETY: this entry runs before either role runtime starts, with bootstrap's
        // signal mask blocked. Each fork branch owns and closes only its inherited resources.
        unsafe {
            let mut fd = None;
            if !flags.intersects(crate::app::server_client::ClientFlags::NO_FORK) {
                core.unbind_for_fork();
                let fork_result = proc_fork_and_daemon();
                core.rebind_after_fork();
                match fork_result {
                    DaemonFork::Parent(descriptor) => return (descriptor, core),
                    DaemonFork::Child(descriptor) => fd = Some(descriptor),
                }
            }
            proc_clear_signals(false);
            if let Err(error) = run_role(|| server_role_main(core, fd, flags, lock)) {
                crate::fatal!(io_errno(&error), "creating Tokio server runtime failed");
            }
            exit(0);
        }
    }
}

async unsafe fn server_role_main(
    core: CoreOwner,
    fd: Option<OwnedFd>,
    flags: crate::app::server_client::ClientFlags,
    lock: Option<ServerLock>,
) {
    let root = core.shared_state();
    let core_state = &*root;
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__start!(|| crate::runtime::trace::ROLE_SERVER);
    let mut driver = match RoleDriver::start(core) {
        Ok(driver) => driver,
        Err(error) => crate::fatal!(io_errno(&error), "starting Tokio server backend failed"),
    };
    core_state.with_server_state(|state| {
        state
            .client_flags
            .set(flags)
    });
    let original_signal_mask =
        crate::runtime::bootstrap::original_mask().expect("Tokio server created outside bootstrap signal guard");
    let process_owner = Process::start(core_state, b"server", original_signal_mask, server_signal);
    *core_state
        .server_state()
        .process
        .borrow_mut() = Some(process_owner);
    // SAFETY: the root owns stable process storage through shutdown; dispatch never holds a process borrow.
    let process = core_state
        .server_state()
        .process()
        .expect("installed server process");
    let process = process.as_ptr();
    server_signal(SIGCHLD, &mut driver.io_context());
    if let Err(error) = crate::runtime::bootstrap::restore_signals() {
        crate::fatal!(io_errno(&error), "restoring Tokio server signals failed");
    }
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__ready!(|| crate::runtime::trace::ROLE_SERVER);
    if log_get_level() > 1 {
        tty_create_log(core_state);
    }
    input_key_build(core_state.utf8());
    utf8_update_width_cache(core_state);
    core_state.with_registry_mut(|registry| registry.clear_window_index());
    core_state.with_registry_mut(|registry| registry.clear_pane_index());
    core_state.with_registry_mut(|registry| registry.clear_session_indices());
    key_bindings_init(core_state);
    core_state
        .control_clients()
        .build_events();
    Events::new(core_state).build_hooks();
    let mut started_at = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    gettimeofday(&raw mut started_at, NULL);
    core_state.set_start_time(started_at);

    let mut listener = ServerListenerState::empty();
    let socket_error = match ServerSocket::new(core_state).create_listener(flags) {
        Ok(socket) => {
            listener.install(socket, &mut driver);
            ServerSocket::new(core_state).update();
            None
        }
        Err(cause) => Some(cause),
    };
    let client_key = if !flags.intersects(crate::app::server_client::ClientFlags::NO_FORK) {
        Some(create_client_from_fd(core_state, fd.expect("forked server has no client descriptor"), &mut driver))
    } else {
        driver
            .io_context()
            .core()
            .global_options()
            .borrow_mut()
            .set_number(b"exit-empty", 0);
        None
    };
    if let Some(lock) = lock {
        lock.release();
    }
    if let Some(cause) = socket_error {
        if let Some(key) = client_key {
            core_state.with_registry_mut(|registry| {
                let client = registry
                    .client_mut(key)
                    .expect("new client disappeared");
                client.exit_message = Some(cause);
                client.retval = 1;
                client
                    .flags
                    .insert(crate::app::server_client::ClientFlags::EXIT);
            });
        } else {
            write_stderr(&[&cause, b"\n"]);
            exit(1);
        }
    }

    server_arm_tidy(
        driver
            .io_context()
            .core(),
    );
    ServerAcl::new(
        driver
            .io_context()
            .core(),
    )
    .init();
    if let Err(error) = proc_loop(process, &mut driver, |driver| {
        listener.drive(core_state, driver);
        server_loop(core_state, driver)
    })
    .await
    {
        crate::fatal!(io_errno(&error), "Tokio server role loop failed");
    }
    listener.cancel(&mut driver);
    if let Err(error) = driver
        .close_pending_owners()
        .await
    {
        crate::fatal!(io_errno(&error), "closing server file and format owners failed");
    }
    let deferred_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while driver.has_deferred_frees() {
        server_dispatch_deferred_frees(&mut driver);
        if tokio::time::Instant::now() >= deferred_deadline {
            crate::fatal!(Errno::last(), "server deferred frees did not close before shutdown deadline");
        }
        tokio::task::yield_now().await;
    }
    if let Err(error) = proc_shutdown(process, &mut driver).await {
        crate::fatal!(io_errno(&error), "flushing Tokio server role failed");
    }
    core_state
        .prompt_history()
        .save();
    if let Err(error) = driver
        .shutdown()
        .await
    {
        crate::fatal!(io_errno(&error), "joining Tokio server tasks failed");
    }
    let process_owner = core_state
        .server_state()
        .process
        .borrow_mut()
        .take();
    drop(process_owner);
    drop(driver);
    drop(root);
    crate::runtime::probe::record_shutdown_completed();
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__stop!(|| ());
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__stopped!(|| ());
}
unsafe fn server_loop(core: &CoreState, driver: &mut RoleDriver) -> i32 {
    let mut format_remaining = driver.format_start_turn_cutoff();
    let mut file_remaining = driver.file_done_turn_cutoff();
    let mut job_remaining = driver.job_request_turn_cutoff();
    server_dispatch_deferred_frees(driver);
    let now = time(ptr::null_mut());
    driver
        .io_context()
        .core()
        .with_server_state(|state| {
            state
                .current_time
                .set(now)
        });
    ClientTtyEvents::dispatch_turn(driver);
    job_request_dispatch(driver, &mut job_remaining);
    job_dispatch(driver);
    endpoint_dispatch(driver);
    driver
        .io_context()
        .dispatch_pane_lifecycle();
    format_job_dispatch(driver, &mut format_remaining);
    file_dispatch(driver, &mut file_remaining);
    loop {
        let mut items = cmdq_next(None, &mut driver.io_context());
        let clients = driver
            .io_context()
            .core()
            .with_registry(|registry| registry.client_keys());
        for key in clients {
            let can_run = driver
                .io_context()
                .core()
                .with_registry(|registry| {
                    let Some(client) = registry.active_client(key) else {
                        return false;
                    };
                    client
                        .flags
                        .contains(crate::app::server_client::ClientFlags::IDENTIFIED)
                        && !client
                            .flags
                            .contains(crate::app::server_client::ClientFlags::DEAD)
                });
            if can_run {
                items += cmdq_next(Some(key), &mut driver.io_context());
            }
        }
        if items == 0 {
            break;
        }
    }
    server_client_loop(core, driver);
    driver
        .io_context()
        .dispatch_pane_lifecycle();
    crate::control::control_lifecycle_dispatch(&mut driver.io_context());
    control_dispatch(
        driver
            .io_context()
            .core(),
    );
    if driver.has_pending_file_done() || driver.has_pending_format_start() || driver.has_pending_job_request() {
        driver
            .io_context()
            .request_core_turn();
    }
    let state = core;
    let owner = OptionOwner::Global;
    let exit_empty = option_number(state, owner, b"exit-empty") != 0;
    let exit_unattached = option_number(state, owner, b"exit-unattached") != 0;
    let exit_requested = state.with_server_state(|state| {
        state
            .exit_requested
            .get()
    });
    if !exit_empty && !exit_requested {
        return 0;
    }
    if !exit_unattached
        && core.with_registry(|registry| {
            registry
                .first_session_key()
                .is_some()
        })
    {
        return 0;
    }
    let attached = core.with_registry(|registry| {
        registry
            .client_keys()
            .into_iter()
            .any(|key| {
                registry
                    .client(key)
                    .expect("active client disappeared")
                    .session_key()
                    .is_some()
            })
    });
    if attached {
        return 0;
    }
    state
        .wait_channels()
        .flush();
    if core.with_registry(|registry| registry.has_active_clients()) {
        return 0;
    }
    if job_still_running(&driver.io_context()) != 0 {
        return 0;
    }
    if driver.has_pending_file_done() || driver.has_pending_format_start() || driver.has_pending_job_request() {
        return 0;
    }
    if driver.has_deferred_frees() {
        return 0;
    }
    1
}

fn server_dispatch_deferred_frees(driver: &mut RoleDriver) {
    driver.dispatch_deferred_free_turn(|io, deferred| match deferred {
        crate::app::core::DeferredFree::Client(key) => {
            if io
                .core()
                .with_registry(|registry| {
                    registry
                        .client(key)
                        .is_some()
                })
            {
                crate::app::server_client::server_client_free_deferred(io.core(), key);
            }
        }
        crate::app::core::DeferredFree::Pane(key) => {
            if io
                .core()
                .with_registry(|registry| {
                    registry
                        .pane(key)
                        .is_some()
                })
            {
                io.core()
                    .panes()
                    .reclaim_pane(key);
            }
        }
        crate::app::core::DeferredFree::Session(key) => io
            .core()
            .sessions()
            .reclaim(key),
        crate::app::core::DeferredFree::WinLink(key) => {
            let owner = io
                .core()
                .with_registry_mut(|registry| registry.remove_winlink(key));
            drop(owner);
        }
    });
}
fn server_send_exit(core: &CoreState) {
    core.wait_channels()
        .flush();
    let clients = core.with_registry(|registry| registry.client_keys());
    for key in clients {
        let active = core.with_registry(|registry| {
            registry
                .active_client(key)
                .is_some()
        });
        if !active {
            continue;
        }
        let suspended = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(key)
                .expect("active client disappeared");
            if client
                .flags
                .contains(crate::app::server_client::ClientFlags::SUSPENDED)
            {
                true
            } else {
                client
                    .flags
                    .insert(crate::app::server_client::ClientFlags::EXIT);
                client.exit_type = crate::app::server_client::ClientExitType::Shutdown;
                false
            }
        });
        if suspended {
            server_client_lost(core, key);
        }
        core.with_registry_mut(|registry| {
            registry
                .client_mut(key)
                .expect("exiting client disappeared")
                .set_session(None)
        });
    }
    let sessions = core.with_registry(|registry| ServerSessions::new(registry).keys());
    for key in sessions {
        core.sessions()
            .destroy(key, true, "server_send_exit");
    }
}
fn server_signal(signal: i32, io: &mut crate::app::driver::IoContext<'_>) {
    // SAFETY: the driver's delivered signal is valid; libc's static text is consumed before another query.
    crate::log_debug!("server_signal: {}", LogBytes(unsafe { c_bytes!(strsignal(signal)) }));
    let core = io.core();
    match signal {
        SIGINT | SIGTERM => {
            core.with_server_state(|state| {
                state
                    .exit_requested
                    .set(true)
            });
            server_send_exit(core);
        }
        SIGCHLD => {
            server_child_signal(io);
        }
        SIGUSR1 => {
            core.with_server_state(|state| {
                state
                    .listener_rebuild_requested
                    .set(true)
            });
        }
        SIGUSR2 => {
            core.server_state()
                .with_process(|process| process.toggle_log());
        }
        _ => {}
    };
}
fn server_child_signal(io: &mut crate::app::driver::IoContext<'_>) {
    let mut status: i32 = 0;
    loop {
        // SAFETY: waitpid writes only this initialized local; the role is the sole child reaper.
        let pid = unsafe { waitpid(WAIT_ANY, &raw mut status, WNOHANG | WUNTRACED) };
        match pid {
            -1 => {
                let error = Errno::last();
                if error == Errno::ECHILD {
                    return;
                }
                crate::fatal!(error, "waitpid failed");
            }
            0 => return,
            _ => {}
        }
        if status & 0xff == 0x7f {
            server_child_stopped(pid, status, io);
        } else if status & 0x7f == 0
            // C `WIFSIGNALED`: truncate to i8 so bit 7 of the 7-bit status becomes the sign.
            || ((status & 0x7f) + 1) as i8 as i32 >> 1 > 0
        {
            server_child_exited(pid, status, io);
        }
    }
}
fn server_child_exited(pid: i32, status: i32, io: &mut crate::app::driver::IoContext<'_>) {
    let core = io.core();
    let panes = core.with_registry(|registry| ServerChildren::new(registry).panes(pid, true));
    for key in panes {
        let id = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(key)
                .expect("exited pane disappeared");
            pane.status = status;
            pane.flags
                .insert(crate::mux::window::PaneFlags::STATUSREADY | crate::mux::window::PaneFlags::EXITED);
            pane.id
        });
        crate::log_debug!("%{} exited", id.get());
        window_pane_wait_finish(core, key);
        spawn_editor_finish(core, key);
        if core.with_registry(|registry| {
            window_pane_destroy_ready(
                registry
                    .pane(key)
                    .expect("exited pane disappeared"),
            )
        }) {
            ServerActions::new(core).destroy_pane(key, true);
        }
    }
    job_check_died(io, pid, status);
}
fn server_child_stopped(pid: i32, status: i32, io: &mut crate::app::driver::IoContext<'_>) {
    let stop_signal = (status & 0xff00) >> 8;
    if stop_signal == SIGTTIN || stop_signal == SIGTTOU {
        return;
    }
    let panes = io
        .core()
        .with_registry(|registry| ServerChildren::new(registry).panes(pid, false));
    let pid = nix::unistd::Pid::from_raw(pid);
    for _ in panes {
        if nix::sys::signal::killpg(pid, nix::sys::signal::Signal::SIGCONT).is_err() {
            let _ = nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGCONT);
        }
    }
    job_check_died(io, pid.as_raw(), status);
}

/// Records one message in the server log, then drops whatever `message-limit`
/// no longer covers.
///
/// The message is assembled in full before it is stored, the way `xvasprintf`
/// produced it, and it ends at its first NUL as the C string did. A refused
/// allocation is fatal for the same reason it was in C:
/// there is no partial message worth keeping, and an abandoned one never enters
/// the log.
pub(crate) fn server_add_message(core: &CoreState, build: impl FnOnce(&mut ByteWriter)) {
    let mut text = match try_build_bytes(build) {
        Ok(text) => text,
        Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
    };
    text.truncate(c_string_bytes(&text).len());
    let text = BString::from(text);
    crate::log_debug!("message: {}", LogBytes(&text));

    let now = crate::mux::session::SessionTime::now();
    let time = timeval {
        tv_sec: now.tv_sec,
        tv_usec: now.tv_usec,
    };
    let limit = option_number(core, OptionOwner::Global, b"message-limit") as u32;
    core.with_server_state(|state| {
        let mut messages = state
            .messages
            .borrow_mut();
        let number = messages.next;
        // Wraps like C: message numbers are a u_int serial, and the trim below uses that wrap.
        messages.next = messages
            .next
            .wrapping_add(1);

        if messages
            .entries
            .try_reserve(1)
            .is_err()
        {
            // `xcalloc` allocated one entry here and reported the bytes it asked
            // for; the native log reports the entry it could not add.
            crate::fatal!(Errno::ENOMEM, "xcalloc: allocating {} bytes", size_of::<MessageEntry>());
        }
        messages
            .entries
            .push_back(MessageEntry {
                text,
                number,
                time,
            });

        server_trim_messages(&mut messages, limit);
    });
}

/// Drops the messages `message-limit` no longer covers.
///
/// The rule is the fixed C tmux one, oddities included, because
/// `message_number` is user visible. Two of those oddities matter:
///
/// - a limit of zero covers nothing, so it drops the message just added as well, because the
///   counter has already moved past it;
/// - the sum wraps with the counter, so around the `u_int` wrap the log is briefly emptied even
///   though the limit did not change.
///
/// Numbers only grow along the log, so the first message still covered ends
/// the sweep.
fn server_trim_messages(messages: &mut ServerMessages, limit: u32) {
    while let Some(oldest) = messages
        .entries
        .front()
    {
        if oldest
            .number
            // Wraps like C: message-limit added to a serial number empties the log at overflow.
            .wrapping_add(limit)
            >= messages.next
        {
            break;
        }
        messages
            .entries
            .pop_front();
    }
}

/// The kept messages, newest first, which is the order `show-messages` prints.
pub(crate) fn server_messages_newest_first(core: &CoreState) -> Vec<MessageEntry> {
    core.with_server_state(|state| {
        state
            .messages
            .borrow()
            .entries
            .iter()
            .rev()
            .cloned()
            .collect()
    })
}

#[cfg(test)]
pub(crate) mod tests {
    mod client_snapshots {
        use super::super::*;
        use crate::app::server_client::Client;

        /// Given a client snapshot, when an owner is detached and another accepted, then traversal
        /// keeps acceptance order, skips the detached key and defers the new client to the next snapshot.
        #[test]
        fn detached_and_new_clients_do_not_change_the_current_snapshot() {
            // Given
            let core = crate::app::core::test_core();
            let insert = || {
                core.with_registry_mut(|registry| {
                    registry
                        .try_insert_client(Box::new(Client::empty()))
                        .unwrap_or_else(|_| panic!("client capacity"))
                })
            };
            let first = insert();
            let detached = insert();
            let last = insert();
            let keys = core.with_registry(|registry| registry.client_keys());

            // When
            assert!(core.with_registry_mut(|registry| registry.detach_client(detached)));
            let added = insert();
            let visited: Vec<_> = keys
                .into_iter()
                .filter(|key| {
                    core.with_registry(|registry| {
                        registry
                            .active_client(*key)
                            .is_some()
                    })
                })
                .collect();

            // Then
            assert_eq!(visited, [first, last], "snapshot order and liveness");
            assert_eq!(core.with_registry(|registry| registry.client_keys()), [first, last, added], "next turn");
        }

        /// Given two role roots, when a client is registered in one, then the other root stays empty.
        #[test]
        fn client_presence_is_root_local() {
            // Given
            let first = crate::app::core::test_core();
            let second = CoreState::new();
            // When
            first.with_registry_mut(|registry| {
                registry
                    .try_insert_client(Box::new(Client::empty()))
                    .unwrap_or_else(|_| panic!("client capacity"))
            });
            // Then
            assert!(first.with_registry(|registry| registry.has_active_clients()), "first root has a client");
            assert!(
                !second.with_registry(|registry| registry.has_active_clients()),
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
                    .server_state()
                    .current_time(),
                0,
                "new root has no completed turn"
            );

            // When
            first
                .server_state()
                .current_time
                .set(123);

            // Then
            assert_eq!(
                first
                    .server_state()
                    .current_time(),
                123,
                "explicit root's turn time"
            );
            assert_eq!(
                second
                    .server_state()
                    .current_time(),
                0,
                "another root's turn time is unchanged"
            );
        }
    }

    mod marked_pane {
        use super::super::*;

        /// Given no resolved objects, when setting the mark, then every target remains absent.
        #[test]
        fn unresolved_targets_clear_the_mark_without_selecting_a_window() {
            // Given
            let core = crate::app::core::test_core();
            // When
            crate::app::server_actions::ServerActions::new(&core).set_marked(None, None, None);
            // Then
            let marked = core.with_server_state(ServerState::marked_pane);
            assert_eq!(marked.session_key(), None, "unresolved session");
            assert_eq!(marked.winlink_key(), None, "unresolved link");
            assert_eq!(marked.window_key(), None, "unresolved window");
            assert_eq!(marked.pane_key(), None, "unresolved pane");
            assert_eq!(marked.index, -1, "cleared mark has no index");
        }
    }

    mod socket_errors {
        use super::super::*;

        /// Given an overlong socket path, when creating a listener, then its raw path survives the error.
        #[test]
        fn oversized_paths_are_rejected_without_a_listener() {
            // Given
            let core = crate::app::core::test_core();
            let mut path = vec![b'x'; 108];
            path[0] = 0xff;
            core.set_socket_path(BString::from(path.clone()));
            // When
            let result =
                ServerSocket::new(&core).create_listener(crate::app::server_client::ClientFlags::empty());
            // Then
            let Err(message) = result else {
                panic!("oversized socket path created a listener")
            };
            let expected = server_socket_error(&path, Errno::ENAMETOOLONG);
            assert_eq!(message, expected, "socket path length error");
        }

        /// Given a non-UTF-8 socket path, when creating an error, then path bytes and error framing stay intact.
        #[test]
        fn error_messages_preserve_socket_path_bytes() {
            // Given
            let path = b"socket-\xff";
            // When
            let message = server_socket_error(path, Errno::ENAMETOOLONG);
            // Then
            assert!(message.starts_with(b"error creating socket-\xff ("), "message {message:?}");
            assert!(message.ends_with(b")"), "message {message:?}");
        }

        /// Given a symlink loop, when its socket error is formatted, then libc wording and raw bytes survive.
        #[test]
        fn symlink_loop_keeps_libc_wording() {
            // Given
            let path = b"socket-\xff";
            // When
            let message = server_socket_error(path, Errno::ELOOP);
            // Then
            assert_eq!(&message[..], b"error creating socket-\xff (Too many levels of symbolic links)");
        }
    }

    pub(crate) mod message {
        //! What the server message log stores, in what order it is read back, and what
        //! `message-limit` drops.
        //!
        //! The log is process-wide state, exactly as `message_log`/`message_next` were,
        //! so the in-process cases take [`LOG_LOCK`] and start from a known counter and
        //! an empty log.
        //!
        //! Allocation failure ends the process, so those cases go through the shared
        //! [`crate::platform::alloc_failure_harness`] instead of being observed here.

        use std::collections::VecDeque;
        use std::sync::{Mutex, MutexGuard, TryLockError};

        use crate::app::log::{log_add_level, log_open};
        use crate::config::options::OptionDef;
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

        use super::super::*;

        static LOG_LOCK: Mutex<()> = Mutex::new(());

        /// Exclusive use of the process-global options maps exercised by this fixture.
        /// Other in-process tests that create options must use this same guard.
        pub(crate) fn global_options_guard() -> MutexGuard<'static, ()> {
            LOG_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        }

        pub(crate) fn try_global_options_guard() -> Option<MutexGuard<'static, ()>> {
            match LOG_LOCK.try_lock() {
                Ok(guard) => Some(guard),
                Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
                Err(TryLockError::WouldBlock) => None,
            }
        }

        /// Exclusive use of the message log: empty, counting from a chosen number, and
        /// with `message-limit` set. A poisoned lock would only hide the failure that
        /// poisoned it, so the guard is taken either way.
        ///
        /// Every sink that records a server message needs this same exclusive setup, so
        /// tests for those sinks take it from here rather than installing a second copy
        /// of the process-wide server options.
        pub(crate) struct MessageLog {
            _guard: MutexGuard<'static, ()>,
            _core: CoreOwner,
        }

        impl MessageLog {
            pub(crate) fn core(&self) -> &CoreState {
                &self._core
            }

            pub(crate) fn new(limit: i64, first_number: u32) -> Self {
                let guard = global_options_guard();
                let core = crate::app::core::test_core();

                let definition = OptionDef::find(b"message-limit").expect("message-limit is a known option");
                {
                    let mut options = core
                        .global_options()
                        .borrow_mut();
                    options.set_default(&core, definition);
                }

                core.with_server_state(|state| {
                    let mut messages = state
                        .messages
                        .borrow_mut();
                    messages
                        .entries
                        .clear();
                    messages.next = first_number;
                });

                let log = Self {
                    _guard: guard,
                    _core: core,
                };
                log.set_limit(limit);
                log
            }

            fn set_limit(&self, limit: i64) {
                self._core
                    .global_options()
                    .borrow_mut()
                    .set_number(b"message-limit", limit);
            }

            /// The stored messages as the bytes and numbers a reader sees, oldest first.
            pub(crate) fn stored(&self) -> Vec<(Vec<u8>, u32)> {
                self._core
                    .with_server_state(|state| {
                        state
                            .messages
                            .borrow()
                            .entries
                            .iter()
                            .map(|message| {
                                (
                                    message
                                        .text
                                        .as_slice()
                                        .to_vec(),
                                    message.number,
                                )
                            })
                            .collect()
                    })
            }

            /// The same messages in the order `show-messages` prints them.
            fn newest_first(&self) -> Vec<(Vec<u8>, u32)> {
                server_messages_newest_first(&self._core)
                    .into_iter()
                    .map(|message| {
                        (
                            message
                                .text
                                .as_slice()
                                .to_vec(),
                            message.number,
                        )
                    })
                    .collect()
            }

            fn add(&self, text: &[u8]) {
                server_add_message(&self._core, |message| message.bytes(text));
            }
        }

        fn owned(text: &[u8], number: u32) -> (Vec<u8>, u32) {
            (text.to_vec(), number)
        }

        #[test]
        fn messages_are_stored_oldest_first_and_read_back_newest_first() {
            let log = MessageLog::new(1000, 0);

            log.add(b"first");
            log.add(b"second");
            log.add(b"third");

            assert_eq!(log.stored(), vec![owned(b"first", 0), owned(b"second", 1), owned(b"third", 2)],);
            assert_eq!(log.newest_first(), vec![owned(b"third", 2), owned(b"second", 1), owned(b"first", 0)],);
        }

        /// The number is the running counter, not a position, so it keeps growing while
        /// the limit keeps the log short.
        #[test]
        fn the_limit_keeps_the_newest_messages_and_their_own_numbers() {
            let log = MessageLog::new(3, 0);

            for text in [b"a", b"b", b"c", b"d", b"e"] {
                log.add(text);
            }

            assert_eq!(log.stored(), vec![owned(b"c", 2), owned(b"d", 3), owned(b"e", 4)],);
        }

        /// A limit of zero covers nothing, so it drops the message that was just added
        /// as well. The comparison is `msg_num + limit >= message_next` against a
        /// counter that has already been advanced past the new message, so this is the
        /// fixed C tmux behaviour rather than a rounding choice made here.
        #[test]
        fn a_zero_limit_keeps_nothing_including_the_new_message() {
            let log = MessageLog::new(0, 0);

            log.add(b"dropped");

            assert!(
                log.stored()
                    .is_empty(),
                "a zero limit kept a message"
            );
        }

        #[test]
        fn a_limit_of_one_keeps_only_the_newest_message() {
            let log = MessageLog::new(1, 0);

            log.add(b"older");
            log.add(b"newest");

            assert_eq!(log.stored(), vec![owned(b"newest", 1)]);
        }

        /// The limit is read on every add, so lowering it takes effect at the next
        /// message rather than at the next server start.
        #[test]
        fn a_changed_limit_applies_to_the_next_message() {
            let log = MessageLog::new(3, 0);
            log.add(b"a");
            log.add(b"b");
            log.add(b"c");
            assert_eq!(
                log.stored()
                    .len(),
                3
            );

            log.set_limit(1);
            log.add(b"d");

            assert_eq!(log.stored(), vec![owned(b"d", 3)]);
        }

        /// Across the `u_int` wrap the comparison wraps with it, which briefly empties
        /// the log even though the limit has not changed. This is odd but it is what
        /// the fixed C tmux does, and `message_number` is user visible, so it is pinned
        /// here rather than quietly corrected.
        #[test]
        fn the_limit_comparison_wraps_with_the_counter() {
            let log = MessageLog::new(3, u32::MAX - 1);

            // (MAX - 1) + 3 wraps to 1, which is not >= MAX, so the new message goes.
            log.add(b"before wrap");
            assert!(
                log.stored()
                    .is_empty(),
                "the wrapped comparison kept a message it drops in C",
            );

            // Now the counter itself wraps to 0 and the sum lands ahead of it again.
            log.add(b"at wrap");
            assert_eq!(log.stored(), vec![owned(b"at wrap", u32::MAX)]);

            log.add(b"after wrap");
            assert_eq!(log.stored(), vec![owned(b"at wrap", u32::MAX), owned(b"after wrap", 0)],);
        }

        /// The message is an arbitrary byte string: it reached the log through `%s`,
        /// which never required UTF-8.
        #[test]
        fn a_message_keeps_its_raw_bytes() {
            let log = MessageLog::new(1000, 0);

            log.add(b"broken \xff\xfe utf-8");

            assert_eq!(log.stored(), vec![owned(b"broken \xff\xfe utf-8", 0)]);
        }

        /// `xvasprintf` produced a C string, so a message ends at its first NUL
        /// rather than carrying bytes no reader could reach.
        #[test]
        fn a_message_ends_at_its_first_nul() {
            let log = MessageLog::new(1000, 0);

            log.add(b"visible\0hidden");

            assert_eq!(log.stored(), vec![owned(b"visible", 0)]);
        }

        /// `show-messages` prints the timestamp, so each message has to carry the time
        /// it was recorded rather than a zeroed field.
        #[test]
        fn a_message_records_when_it_arrived() {
            let log = MessageLog::new(1000, 0);
            let before = crate::mux::session::SessionTime::now();

            log.add(b"timed");

            let recorded = log
                ._core
                .with_server_state(|state| {
                    state
                        .messages
                        .borrow()
                        .entries[0]
                        .time
                });
            assert!(
                recorded.tv_sec >= before.tv_sec,
                "message time {} predates the call at {}",
                recorded.tv_sec,
                before.tv_sec,
            );
        }

        /// Bytes the child's message carries. The length is odd and unusual so no
        /// unrelated allocation in the child matches the message reservation.
        const MESSAGE_SIZE: usize = 6151;

        const CHILD_ENV: &str = "SOMA_SERVER_MESSAGE_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "app::server::tests::message::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-server-message-allocation-";
        const PROCEEDED: &str = "proceeded";

        /// Bytes the interposer refuses to make the log reservation fail. An empty
        /// `VecDeque` reserves a whole first block, so the size is measured rather than
        /// assumed.
        fn log_reserve_malloc_size() -> usize {
            let mut probe = VecDeque::<MessageEntry>::new();
            probe
                .try_reserve(1)
                .expect("probe reserve for the empty message log");
            probe.capacity() * size_of::<MessageEntry>()
        }

        #[test]
        fn message_allocation_failure_exits_like_fatal() {
            // `xvasprintf` is what the fixed C tmux reported for this same failure.
            prove_fatal("server-message", MESSAGE_SIZE, "fatal: Cannot allocate memory: xvasprintf");
        }

        #[test]
        fn log_allocation_failure_exits_like_fatal() {
            // `xcalloc` allocated the entry here, and reported the bytes it asked for.
            prove_fatal(
                "server-message-log",
                log_reserve_malloc_size(),
                &format!(
                    "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                    size_of::<MessageEntry>()
                ),
            );
        }

        /// Negative control: the same child and the same payload with only the refused
        /// reservation removed. The message is then stored, so the fatal exits above
        /// are attributable to the injected failure rather than to the payload or the
        /// harness.
        #[test]
        fn adding_a_message_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("server-message-control");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, MESSAGE_SIZE, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root
                    .join(PROCEEDED)
                    .is_file(),
                "control child never stored its message",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the message allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize, expected_fatal: &str) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let child_stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !child_stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{child_stderr}",
            );
            assert_timestamped_fatal(&log, expected_fatal);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{case} stored a message after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the message allocation directory");
        }

        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            // `fatal` reports to the log file rather than to a standard stream.
            log_add_level();
            log_open(b"server-message-allocation");

            let log = MessageLog::new(1000, 0);

            // The payload is built with spare capacity, before arming, so neither its
            // own buffer nor its length can be confused with the reservations under
            // test.
            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');

            arm_interposer();
            log.add(&text);

            assert_eq!(log.stored(), vec![owned(&text, 0)], "the message did not reach the log",);
            std::fs::write(PROCEEDED, b"1").expect("failed to record message allocation progress");
        }
    }
}
