use crate::app::server_acl::{ServerAclMap, server_acl_init, server_acl_join};
use crate::app::server_client::server_client_create;
use crate::app::server_client::{
    server_client_create_connection, server_client_dispatch_tty, server_client_loop, server_client_lost,
};
use crate::app::server_fn::server_destroy_pane;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_valid_state};
use crate::command::cmd_queue::cmdq_next;
pub use crate::mux::session::Session;
use crate::mux::session::{session_destroy, sessions_clear, sessions_empty, sessions_first, sessions_next};
use crate::mux::spawn::spawn_editor_finish;
pub use crate::mux::window::{Pane, WinLink};
use crate::mux::window::{
    all_window_panes_clear, window_pane_destroy_ready, window_pane_wait_finish, windows_clear, windows_first,
    windows_next,
};
use bstr::BString;
use nix::errno::Errno;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::os::fd::FromRawFd;
use std::os::unix::net::UnixListener as StdUnixListener;
use std::ptr::{self, NonNull};
use tokio::net::UnixListener;
use tokio::sync::watch;

use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes};

use crate::app::core::CoreOwner;
use crate::app::driver::{RoleDriver, run_role};
use crate::app::endpoint::endpoint_dispatch;
use crate::app::file::file_dispatch;
use crate::control::control_dispatch;
use crate::events::hooks::hooks_build_events;
use crate::format::{format_job_dispatch, format_tidy_jobs};
use crate::ipc::transport::run_listener;
use crate::process::job::{job_check_died, job_dispatch, job_request_dispatch, job_still_running};
use crate::process::proc::Process;
use crate::process::proc::{
    DaemonFork, proc_clear_signals, proc_fork_and_daemon, proc_loop, proc_shutdown, proc_start, proc_toggle_log,
};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{
    IoTaskKind, ModelLink, QuiesceIntent, ResourceLifecycle, TaskMetadata, UnregisteredResource,
};

use crate::app::log::{LogBytes, log_get_level};
use crate::app::tmux::{c_bytes, get_timer, setblocking};
use crate::command::cmd_wait_for::cmd_wait_for_flush;
use crate::config::key_bindings::key_bindings_init;
use crate::config::options::{OptionOwner, number as option_number};
use crate::control::notify::control_build_events;
pub use crate::platform::libc_bindings::{
    __CONST_SOCKADDR_ARG, __mode_t, __socket_type, AF_UNIX, S_IRGRP, S_IROTH, S_IRUSR, S_IRWXG, S_IRWXO,
    S_IXGRP, S_IXOTH, S_IXUSR, SIGCHLD, SIGCONT, SIGINT, SIGTERM, SIGTTIN, SIGTTOU, SIGUSR1, SIGUSR2, WAIT_ANY,
    WNOHANG, WUNTRACED, sa_family_t, sockaddr, sockaddr_un, socklen_t, stat, timeval,
};
use crate::platform::libc_bindings::{
    bind, chmod, close, exit, free, gettimeofday, kill, killpg, libc_stat as stat, listen, malloc_trim, socket,
    strerror, strsignal, time, umask, unlink, waitpid,
};
use crate::platform::write_stderr;
use crate::terminal::input_keys::input_key_build;
use crate::terminal::tty::tty_create_log;
use crate::terminal::utf8::utf8_update_width_cache;
use crate::ui::prompt_history::prompt_save_history;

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
pub use crate::platform::libc_bindings::ACCESSPERMS;
pub use crate::platform::libc_bindings::NULL;

/// Iterates active clients in accept order, rechecking each snapshotted key.
macro_rules! server_clients {
    (snapshot) => {{
        let core = $crate::app::core::current_core();
        let keys = core.with_registry(|registry| registry.client_keys());
        keys.into_iter().filter_map(move |key| {
            core.with_registry(|registry| {
                registry.active_client(key).map(|client| std::ptr::from_ref(client).cast_mut())
            })
        })
    }};
    (first) => {{
        let core = $crate::app::core::current_core();
        core.with_registry(|registry| {
            registry.first_client().map_or(std::ptr::null_mut(), |client| std::ptr::from_ref(client).cast_mut())
        })
    }};
    (is_empty) => {{
        let core = $crate::app::core::current_core();
        core.with_registry(|registry| !registry.has_active_clients())
    }};
}
pub(crate) use server_clients;

struct ServerMessages {
    entries: VecDeque<MessageEntry>,
    next: u32,
}

/// Mutable state owned by one server role root.
pub(crate) struct ServerState {
    process: Cell<Option<NonNull<Process>>>,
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
            process: Cell::new(None),
            client_flags: Cell::new(crate::app::server_client::ClientFlags::empty()),
            exit_requested: Cell::new(false),
            listener_rebuild_requested: Cell::new(false),
            marked_pane: Cell::new(FindState::EMPTY),
            acl_entries: RefCell::new(ServerAclMap::new()),
            messages: RefCell::new(ServerMessages {
                entries: VecDeque::new(),
                next: 0,
            }),
            current_time: Cell::new(0),
            socket_attached: Cell::new(None),
        }
    }

    pub(crate) fn current_time(&self) -> i64 {
        self.current_time
            .get()
    }

    pub(crate) fn with_acl_entries<R>(&self, use_entries: impl FnOnce(&mut ServerAclMap) -> R) -> R {
        use_entries(
            &mut self
                .acl_entries
                .borrow_mut(),
        )
    }
}

macro_rules! with_current_server_state {
    ($use_state:expr) => {{
        let core = crate::app::core::current_core();
        // SAFETY: `current_core` only returns the root bound to this role thread.
        unsafe { core.state().with_server_state($use_state) }
    }};
}

pub(crate) fn server_proc() -> *mut Process {
    with_current_server_state!(|state: &ServerState| {
        state
            .process
            .get()
            .map_or(ptr::null_mut(), NonNull::as_ptr)
    })
}

pub(crate) fn current_time() -> i64 {
    with_current_server_state!(ServerState::current_time)
}

pub(crate) fn marked_pane_state() -> FindState {
    with_current_server_state!(|state: &ServerState| state
        .marked_pane
        .get())
}

pub(crate) fn update_marked_pane_state(update: impl FnOnce(&mut FindState)) {
    with_current_server_state!(|state: &ServerState| {
        let mut marked = state
            .marked_pane
            .get();
        update(&mut marked);
        state
            .marked_pane
            .set(marked);
    });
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

    /// Takes ownership of the live descriptor returned by `server_create_socket`.
    unsafe fn install(&mut self, fd: i32, driver: &mut RoleDriver) {
        let listener = StdUnixListener::from_raw_fd(fd);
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

    unsafe fn drive(&mut self, driver: &mut RoleDriver) {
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
        let core = driver
            .io_context()
            .core_handle();
        let rebuild_requested = core
            .state()
            .with_server_state(|state| {
                state
                    .listener_rebuild_requested
                    .replace(false)
            });
        if rebuild_requested {
            let flags = core
                .state()
                .with_server_state(|state| {
                    state
                        .client_flags
                        .get()
                });
            if let Ok(fd) = server_create_socket(flags) {
                self.install(fd, driver);
                server_update_socket();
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
                .state()
                .with_server_state(|state| {
                    state
                        .exit_requested
                        .get()
                });
            if Some(accepted.source) != active_source || exit_requested {
                accepted_count += 1;
                continue;
            }
            let c = server_client_create_connection(accepted.connection, driver);
            let client = &mut *c;
            if !server_acl_join(client) {
                client.exit_message = Some(BString::from(b"access not allowed"));
                client.retval = 1;
                client
                    .flags
                    .insert(crate::app::server_client::ClientFlags::EXIT);
            }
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
pub unsafe fn server_set_marked(session: *mut Session, winlink: *mut WinLink, pane: *mut Pane) {
    update_marked_pane_state(|marked| {
        cmd_find_clear_state(marked, FindFlags::empty());
        marked.set_session(session.as_ref());
        let winlink = winlink.as_ref();
        marked.set_winlink(winlink);
        if let Some(winlink) = winlink {
            marked.set_window(
                winlink
                    .window()
                    .as_ref(),
            );
        }
        marked.set_pane(pane.as_ref());
    });
}
pub fn server_clear_marked() {
    update_marked_pane_state(|marked| cmd_find_clear_state(marked, FindFlags::empty()));
}
pub unsafe fn server_is_marked(session: *mut Session, winlink: *mut WinLink, pane: *mut Pane) -> i32 {
    if session.is_null() || winlink.is_null() || pane.is_null() {
        return 0;
    }
    let marked = marked_pane_state();
    if marked.session() != session || marked.winlink() != winlink || marked.pane() != pane {
        return 0;
    }
    server_check_marked()
}
pub unsafe fn server_check_marked() -> i32 {
    let mut marked = marked_pane_state();
    cmd_find_valid_state(&mut marked)
}
fn io_errno(error: &std::io::Error) -> Errno {
    match error.raw_os_error() {
        Some(raw) => Errno::from_raw(raw),
        None => Errno::EINVAL,
    }
}

fn server_socket_error(socket_path: &[u8], error: Errno) -> BString {
    let reason = unsafe { c_bytes!(strerror(error as i32)) };
    let message = match try_build_bytes(|message| {
        message.bytes(b"error creating ");
        message.bytes(socket_path);
        message.bytes(b" (");
        message.bytes(reason);
        message.bytes(b")");
    }) {
        Ok(message) => message,
        Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
    };
    BString::from(message)
}

pub unsafe fn server_create_socket(flags: crate::app::server_client::ClientFlags) -> Result<i32, BString> {
    let socket_path = crate::app::core::current_core()
        .state()
        .socket_path();
    let socket_path_c = build_c_string_or_fatal(|value| value.bytes(&socket_path));
    let mut sa: sockaddr_un = sockaddr_un {
        sun_family: 0,
        sun_path: [0; 108],
    };
    sa.sun_family = AF_UNIX as sa_family_t;
    if socket_path.len()
        >= sa
            .sun_path
            .len()
    {
        return Err(server_socket_error(&socket_path, Errno::ENAMETOOLONG));
    }
    ptr::copy_nonoverlapping(
        socket_path.as_ptr(),
        sa.sun_path
            .as_mut_ptr()
            .cast::<u8>(),
        socket_path.len(),
    );
    unlink(socket_path_c.as_ptr());

    let fd = socket(AF_UNIX, __socket_type::SOCK_STREAM.0 as i32, 0);
    if fd == -1 {
        return Err(server_socket_error(&socket_path, Errno::last()));
    }
    let mask = if flags.intersects(crate::app::server_client::ClientFlags::DEFAULT_SOCKET) {
        umask((S_IXUSR | S_IXGRP | S_IRWXO) as __mode_t)
    } else {
        umask((S_IXUSR | S_IRWXG | S_IRWXO) as __mode_t)
    };
    if bind(
        fd,
        __CONST_SOCKADDR_ARG {
            __sockaddr__: ptr::from_mut(&mut sa)
                .cast::<sockaddr>()
                .cast_const(),
        },
        size_of::<sockaddr_un>() as socklen_t,
    ) == -1
    {
        let error = Errno::last();
        umask(mask);
        close(fd);
        return Err(server_socket_error(&socket_path, error));
    }
    umask(mask);
    if listen(fd, 128) == -1 {
        let error = Errno::last();
        close(fd);
        return Err(server_socket_error(&socket_path, error));
    }
    setblocking(fd, 0);
    Ok(fd)
}
unsafe fn server_arm_tidy(core: crate::app::core::CoreHandle) {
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

pub(crate) unsafe fn server_handle_tidy_due(core: crate::app::core::CoreHandle) {
    let started = get_timer();
    format_tidy_jobs(core);
    malloc_trim(0);
    crate::log_debug!(
        "server_tidy_event: took {} milliseconds",
        // Wraps like C: a stepped-back clock subtracts modulo 2^64.
        get_timer().wrapping_sub(started),
    );
    server_arm_tidy(core);
}
pub unsafe fn server_start(
    mut core: CoreOwner,
    flags: crate::app::server_client::ClientFlags,
    lockfd: i32,
    lockfile: *mut ::core::ffi::c_char,
) -> (i32, CoreOwner) {
    let mut fd = 0;
    if !flags.intersects(crate::app::server_client::ClientFlags::NO_FORK) {
        core.unbind_for_fork();
        let fork_result = proc_fork_and_daemon();
        core.rebind_after_fork();
        match fork_result {
            DaemonFork::Parent(descriptor) => return (descriptor, core),
            DaemonFork::Child(descriptor) => fd = descriptor,
        }
    }
    proc_clear_signals(false);
    if let Err(error) = run_role(|| server_role_main(core, fd, flags, lockfd, lockfile)) {
        crate::fatal!(io_errno(&error), "creating Tokio server runtime failed");
    }
    exit(0);
}

async unsafe fn server_role_main(
    core: CoreOwner,
    fd: i32,
    flags: crate::app::server_client::ClientFlags,
    lockfd: i32,
    lockfile: *mut ::core::ffi::c_char,
) {
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__start!(|| crate::runtime::trace::ROLE_SERVER);
    let mut driver = match RoleDriver::start(core) {
        Ok(driver) => driver,
        Err(error) => crate::fatal!(io_errno(&error), "starting Tokio server backend failed"),
    };
    let core_handle = driver
        .io_context()
        .core_handle();
    core_handle
        .state()
        .with_server_state(|state| {
            state
                .client_flags
                .set(flags)
        });
    let original_signal_mask =
        crate::runtime::bootstrap::original_mask().expect("Tokio server created outside bootstrap signal guard");
    let mut process_owner = proc_start(b"server", original_signal_mask, server_signal);
    let process = ptr::from_mut(process_owner.as_mut());
    core_handle
        .state()
        .with_server_state(|state| {
            state
                .process
                .set(NonNull::new(process))
        });
    server_signal(SIGCHLD, &mut driver.io_context());
    if let Err(error) = crate::runtime::bootstrap::restore_signals() {
        crate::fatal!(io_errno(&error), "restoring Tokio server signals failed");
    }
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__ready!(|| crate::runtime::trace::ROLE_SERVER);
    if log_get_level() > 1 {
        tty_create_log(core_handle);
    }
    if 0 != 0 {
        crate::fatal!(Errno::last(), "pledge failed");
    }
    input_key_build();
    utf8_update_width_cache(core_handle);
    windows_clear(core_handle);
    all_window_panes_clear(core_handle);
    sessions_clear(core_handle);
    key_bindings_init();
    control_build_events();
    hooks_build_events();
    let core_handle = driver
        .io_context()
        .core_handle();
    let mut started_at = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    gettimeofday(&raw mut started_at, NULL);
    core_handle
        .state()
        .set_start_time(started_at);

    let listener_result = server_create_socket(flags);
    let mut listener = ServerListenerState::empty();
    if let Ok(listener_fd) = &listener_result {
        listener.install(*listener_fd, &mut driver);
        server_update_socket();
    }
    let c = if !flags.intersects(crate::app::server_client::ClientFlags::NO_FORK) {
        server_client_create(fd, &mut driver)
    } else {
        core_handle
            .state()
            .global_options()
            .borrow_mut()
            .set_number(b"exit-empty", 0);
        ptr::null_mut()
    };
    if lockfd >= 0 {
        unlink(lockfile);
        free(lockfile.cast());
        close(lockfd);
    }
    if let Err(cause) = listener_result {
        if !c.is_null() {
            (*c).exit_message = Some(cause);
            (*c).retval = 1;
            (*c).flags
                .insert(crate::app::server_client::ClientFlags::EXIT);
        } else {
            write_stderr(&[&cause, b"\n"]);
            exit(1);
        }
    }

    server_arm_tidy(core_handle);
    server_acl_init();
    if let Err(error) = proc_loop(process, &mut driver, |driver| {
        listener.drive(driver);
        server_loop(driver)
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
    prompt_save_history(core_handle);
    if let Err(error) = driver
        .shutdown()
        .await
    {
        crate::fatal!(io_errno(&error), "joining Tokio server tasks failed");
    }
    drop(process_owner);
    core_handle
        .state()
        .with_server_state(|state| {
            state
                .process
                .set(None)
        });
    drop(driver);
    crate::runtime::probe::record_shutdown_completed();
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__stop!(|| ());
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__stopped!(|| ());
}
unsafe fn server_loop(driver: &mut RoleDriver) -> i32 {
    let mut format_remaining = driver.format_start_turn_cutoff();
    let mut file_remaining = driver.file_done_turn_cutoff();
    let mut job_remaining = driver.job_request_turn_cutoff();
    server_dispatch_deferred_frees(driver);
    let core = driver
        .io_context()
        .core_handle();
    core.state()
        .with_server_state(|state| {
            state
                .current_time
                .set(time(ptr::null_mut()))
        });
    server_client_dispatch_tty(driver);
    job_request_dispatch(driver, &mut job_remaining);
    job_dispatch(driver);
    endpoint_dispatch(driver);
    crate::mux::window::window_pane_lifecycle_dispatch(&mut driver.io_context());
    format_job_dispatch(driver, &mut format_remaining);
    file_dispatch(driver, &mut file_remaining);
    loop {
        let mut items = cmdq_next(ptr::null_mut(), &mut driver.io_context());
        for client_pointer in server_clients!(snapshot) {
            let dispatch = {
                let client = &*client_pointer;
                client
                    .flags
                    .contains(crate::app::server_client::ClientFlags::IDENTIFIED)
                    && !client
                        .flags
                        .contains(crate::app::server_client::ClientFlags::DEAD)
            };
            if dispatch {
                items += cmdq_next(client_pointer, &mut driver.io_context());
            }
        }
        if items == 0 {
            break;
        }
    }
    server_client_loop(driver);
    crate::mux::window::window_pane_lifecycle_dispatch(&mut driver.io_context());
    crate::control::control_lifecycle_dispatch(&mut driver.io_context());
    control_dispatch();
    if driver.has_pending_file_done() || driver.has_pending_format_start() || driver.has_pending_job_request() {
        driver
            .io_context()
            .request_core_turn();
    }
    let state = core.state();
    let owner = OptionOwner::Global;
    let exit_empty = option_number(state, owner, b"exit-empty");
    let exit_unattached = option_number(state, owner, b"exit-unattached");
    let exit_requested = state.with_server_state(|state| {
        state
            .exit_requested
            .get()
    });
    if exit_empty == 0 && !exit_requested {
        return 0;
    }
    if exit_unattached == 0 {
        if sessions_empty() == 0 {
            return 0;
        }
    }
    for client_pointer in server_clients!(snapshot) {
        let client = &*client_pointer;
        if !client
            .session()
            .is_null()
        {
            return 0;
        }
    }
    cmd_wait_for_flush(state);
    if !server_clients!(is_empty) {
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
    driver.dispatch_deferred_free_turn(|io, deferred| unsafe {
        match deferred {
            crate::app::core::DeferredFree::Client(key) => {
                let client = io
                    .core_handle()
                    .with_registry(|registry| {
                        registry
                            .client(key)
                            .map(|client| ptr::from_ref(client).cast_mut())
                    });
                if let Some(client) = client {
                    crate::app::server_client::server_client_free_deferred(client);
                }
            }
            crate::app::core::DeferredFree::Pane(key) => {
                let pane = io
                    .core_handle()
                    .with_registry(|registry| {
                        let pane = registry.pane_mut(key)?;
                        Some(ptr::from_mut(pane))
                    });
                if let Some(pane) = pane {
                    crate::mux::window::window_pane_reclaim_deferred(pane);
                }
            }
            crate::app::core::DeferredFree::Session(key) => {
                let session = io
                    .core_handle()
                    .with_registry(|registry| {
                        registry
                            .session_mut(key)
                            .map(|session| ptr::from_mut(session))
                    });
                if let Some(session) = session {
                    crate::mux::session::session_free_deferred(session);
                }
            }
            crate::app::core::DeferredFree::WinLink(key) => {
                let owner = io
                    .core_handle()
                    .with_registry(|registry| registry.remove_winlink(key));
                drop(owner);
            }
        }
    });
}
unsafe fn server_send_exit() {
    cmd_wait_for_flush(crate::app::core::current_core().state());
    for client_pointer in server_clients!(snapshot) {
        let suspended = (*client_pointer)
            .flags
            .contains(crate::app::server_client::ClientFlags::SUSPENDED);
        if suspended {
            server_client_lost(client_pointer);
        } else {
            let client = &mut *client_pointer;
            client
                .flags
                .insert(crate::app::server_client::ClientFlags::EXIT);
            client.exit_type = crate::app::server_client::ClientExitType::Shutdown;
        }
        (&mut *client_pointer).set_session(None);
    }
    let mut session_pointer = sessions_first();
    while !session_pointer.is_null() {
        let next_session = sessions_next(session_pointer);
        session_destroy(session_pointer, 1, c"server_send_exit".as_ptr());
        session_pointer = next_session;
    }
}
pub unsafe fn server_update_socket() {
    let mut metadata: stat = std::mem::zeroed();
    let mut session_pointer = sessions_first();
    let attached = loop {
        if session_pointer.is_null() {
            break false;
        }
        if (*session_pointer).attached != 0 {
            break true;
        } else {
            session_pointer = sessions_next(session_pointer);
        }
    };
    let core = crate::app::core::current_core();
    let unchanged = core
        .state()
        .with_server_state(|state| {
            if state
                .socket_attached
                .get()
                == Some(attached)
            {
                return true;
            }
            state
                .socket_attached
                .set(Some(attached));
            false
        });
    let socket_path = core
        .state()
        .socket_path();
    let socket_path = build_c_string_or_fatal(|value| value.bytes(&socket_path));
    if unchanged || stat(socket_path.as_ptr(), &raw mut metadata) != 0 {
        return;
    }
    let mut mode = (metadata.st_mode & ACCESSPERMS as __mode_t) as i32;
    if attached {
        if mode & S_IRUSR != 0 {
            mode |= S_IXUSR;
        }
        if mode & S_IRGRP != 0 {
            mode |= S_IXGRP;
        }
        if mode & S_IROTH != 0 {
            mode |= S_IXOTH;
        }
    } else {
        mode &= !(S_IXUSR | S_IXGRP | S_IXOTH);
    }
    chmod(socket_path.as_ptr(), mode as __mode_t);
}
unsafe fn server_signal(signal: i32, io: &mut crate::app::driver::IoContext<'_>) {
    crate::log_debug!("server_signal: {}", LogBytes(c_bytes!(strsignal(signal))));
    let core = io.core_handle();
    match signal {
        SIGINT | SIGTERM => {
            core.state()
                .with_server_state(|state| {
                    state
                        .exit_requested
                        .set(true)
                });
            server_send_exit();
        }
        SIGCHLD => {
            server_child_signal(io);
        }
        SIGUSR1 => {
            core.state()
                .with_server_state(|state| {
                    state
                        .listener_rebuild_requested
                        .set(true)
                });
        }
        SIGUSR2 => {
            let process = core
                .state()
                .with_server_state(|state| {
                    state
                        .process
                        .get()
                        .map_or(ptr::null_mut(), NonNull::as_ptr)
                });
            proc_toggle_log(process);
        }
        _ => {}
    };
}
unsafe fn server_child_signal(io: &mut crate::app::driver::IoContext<'_>) {
    let mut status: i32 = 0;
    loop {
        let pid = waitpid(WAIT_ANY, &raw mut status, WNOHANG | WUNTRACED);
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
unsafe fn server_child_exited(pid: i32, status: i32, io: &mut crate::app::driver::IoContext<'_>) {
    let mut window_pointer = windows_first();
    while !window_pointer.is_null() {
        let next_window = windows_next(window_pointer);
        let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
        while !pane_pointer.is_null() {
            let pane = &mut *pane_pointer;
            if pane.pid == pid {
                pane.status = status;
                pane.flags
                    .insert(crate::mux::window::PaneFlags::STATUSREADY);
                crate::log_debug!(
                    "%{} exited",
                    pane.id
                        .get()
                );
                pane.flags
                    .insert(crate::mux::window::PaneFlags::EXITED);
                window_pane_wait_finish(pane_pointer);
                spawn_editor_finish(&mut *pane_pointer);
                if window_pane_destroy_ready(pane_pointer) != 0 {
                    server_destroy_pane(pane_pointer, true);
                }
                break;
            } else {
                pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
            }
        }
        window_pointer = next_window;
    }
    job_check_died(io, pid, status);
}
unsafe fn server_child_stopped(pid: i32, status: i32, io: &mut crate::app::driver::IoContext<'_>) {
    let stop_signal = (status & 0xff00) >> 8;
    if stop_signal == SIGTTIN || stop_signal == SIGTTOU {
        return;
    }
    let mut window_pointer = windows_first();
    while !window_pointer.is_null() {
        let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
        while !pane_pointer.is_null() {
            if (*pane_pointer).pid == pid {
                if killpg(pid, SIGCONT) != 0 {
                    kill(pid, SIGCONT);
                }
            }
            pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
        }
        window_pointer = windows_next(window_pointer);
    }
    job_check_died(io, pid, status);
}
/// Records one message in the server log, then drops whatever `message-limit`
/// no longer covers.
///
/// The message is assembled in full before it is stored, the way `xvasprintf`
/// produced it, and it ends at its first NUL as the C string did. A refused
/// allocation is fatal for the same reason it was in C:
/// there is no partial message worth keeping, and an abandoned one never enters
/// the log.
pub(crate) unsafe fn server_add_message(build: impl FnOnce(&mut ByteWriter)) {
    let mut text = match try_build_bytes(build) {
        Ok(text) => text,
        Err(_) => crate::fatal!(Errno::ENOMEM, "xvasprintf"),
    };
    text.truncate(c_string_bytes(&text).len());
    let text = BString::from(text);
    crate::log_debug!("message: {}", LogBytes(&text));

    let mut time = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    gettimeofday(&raw mut time, NULL);

    let core = crate::app::core::current_core();
    let state = core.state();
    let limit = option_number(state, OptionOwner::Global, b"message-limit") as u32;
    state.with_server_state(|state| {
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
pub(crate) fn server_messages_newest_first() -> Vec<MessageEntry> {
    with_current_server_state!(|state: &ServerState| {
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
            pub(crate) unsafe fn new(limit: i64, first_number: u32) -> Self {
                let guard = global_options_guard();
                let core = crate::app::core::test_core();

                let definition = OptionDef::find(b"message-limit").expect("message-limit is a known option");
                {
                    let mut options = core
                        .handle()
                        .state()
                        .global_options()
                        .borrow_mut();
                    options.set_default(definition);
                }

                core.handle()
                    .state()
                    .with_server_state(|state| {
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
                unsafe {
                    let state = self
                        ._core
                        .handle()
                        .state();
                    state
                        .global_options()
                        .borrow_mut()
                        .set_number(b"message-limit", limit);
                }
            }

            /// The stored messages as the bytes and numbers a reader sees, oldest first.
            pub(crate) fn stored(&self) -> Vec<(Vec<u8>, u32)> {
                unsafe {
                    self._core
                        .handle()
                        .state()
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
            }

            /// The same messages in the order `show-messages` prints them.
            fn newest_first(&self) -> Vec<(Vec<u8>, u32)> {
                server_messages_newest_first()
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
                unsafe { server_add_message(|message| message.bytes(text)) };
            }
        }

        fn owned(text: &[u8], number: u32) -> (Vec<u8>, u32) {
            (text.to_vec(), number)
        }

        #[test]
        fn messages_are_stored_oldest_first_and_read_back_newest_first() {
            let log = unsafe { MessageLog::new(1000, 0) };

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
            let log = unsafe { MessageLog::new(3, 0) };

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
            let log = unsafe { MessageLog::new(0, 0) };

            log.add(b"dropped");

            assert!(
                log.stored()
                    .is_empty(),
                "a zero limit kept a message"
            );
        }

        #[test]
        fn a_limit_of_one_keeps_only_the_newest_message() {
            let log = unsafe { MessageLog::new(1, 0) };

            log.add(b"older");
            log.add(b"newest");

            assert_eq!(log.stored(), vec![owned(b"newest", 1)]);
        }

        /// The limit is read on every add, so lowering it takes effect at the next
        /// message rather than at the next server start.
        #[test]
        fn a_changed_limit_applies_to_the_next_message() {
            let log = unsafe { MessageLog::new(3, 0) };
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
            let log = unsafe { MessageLog::new(3, u32::MAX - 1) };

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
            let log = unsafe { MessageLog::new(1000, 0) };

            log.add(b"broken \xff\xfe utf-8");

            assert_eq!(log.stored(), vec![owned(b"broken \xff\xfe utf-8", 0)]);
        }

        /// `xvasprintf` produced a C string, so a message ends at its first NUL
        /// rather than carrying bytes no reader could reach.
        #[test]
        fn a_message_ends_at_its_first_nul() {
            let log = unsafe { MessageLog::new(1000, 0) };

            log.add(b"visible\0hidden");

            assert_eq!(log.stored(), vec![owned(b"visible", 0)]);
        }

        /// `show-messages` prints the timestamp, so each message has to carry the time
        /// it was recorded rather than a zeroed field.
        #[test]
        fn a_message_records_when_it_arrived() {
            let log = unsafe { MessageLog::new(1000, 0) };
            let mut before = timeval {
                tv_sec: 0,
                tv_usec: 0,
            };
            unsafe { gettimeofday(&raw mut before, NULL) };

            log.add(b"timed");

            let recorded = unsafe {
                log._core
                    .handle()
                    .state()
                    .with_server_state(|state| {
                        state
                            .messages
                            .borrow()
                            .entries[0]
                            .time
                    })
            };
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

            let log = unsafe { MessageLog::new(1000, 0) };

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
