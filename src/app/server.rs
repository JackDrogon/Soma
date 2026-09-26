use crate::app::server_acl::{server_acl_init, server_acl_join};
use crate::app::server_client::server_client_create;
pub use crate::app::server_client::{CLIENT_DEAD, client};
use crate::app::server_client::{
    server_client_create_connection, server_client_dispatch_tty, server_client_loop, server_client_lost,
};
use crate::app::server_fn::server_destroy_pane;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state, cmd_find_valid_state};
use crate::command::cmd_queue::cmdq_next;
pub use crate::mux::session::session;
use crate::mux::session::{session_destroy, sessions_clear, sessions_empty, sessions_first, sessions_next};
use crate::mux::spawn::spawn_editor_finish;
use crate::mux::window::{
    all_window_panes_clear, window_pane_destroy_ready, window_pane_wait_finish, windows_clear, windows_first,
    windows_next,
};
pub use crate::mux::window::{window, window_pane, winlink};
use std::collections::VecDeque;
use std::ffi::CString;
use std::os::fd::FromRawFd;
use std::os::unix::net::UnixListener as StdUnixListener;
use tokio::net::UnixListener;
use tokio::sync::watch;

use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal};

use crate::config::options::{options_get_number, options_set_number};

use crate::app::driver::{RoleDriver, run_role};
use crate::app::endpoint::endpoint_dispatch;
use crate::app::file::file_dispatch;
use crate::control::control_dispatch;
use crate::events::hooks::hooks_build_events;
use crate::format::{format_job_dispatch, format_tidy_jobs};
use crate::ipc::transport::run_listener;
use crate::process::job::{job_check_died, job_dispatch, job_still_running};
pub use crate::process::proc::tmuxproc;
use crate::process::proc::{
    proc_clear_signals, proc_fork_and_daemon, proc_loop, proc_prepare_signals, proc_set_original_signal_mask,
    proc_shutdown, proc_start, proc_toggle_log,
};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{
    IoTaskKind, ModelLink, QuiesceIntent, ResourceLifecycle, TaskMetadata, UnregisteredResource,
};

use crate::app::log::{fatal, log_debug, log_get_level};
use crate::app::tmux::{get_timer, global_options, setblocking, socket_path, start_time};
use crate::command::cmd_wait_for::cmd_wait_for_flush;
use crate::config::key_bindings::key_bindings_init;
use crate::control::notify::control_build_events;
pub use crate::platform::libc_bindings::{
    __CONST_SOCKADDR_ARG, __mode_t, __socket_type, AF_UNIX, ECHILD, EINVAL, ENAMETOOLONG, ENOMEM, S_IRGRP,
    S_IROTH, S_IRUSR, S_IRWXG, S_IRWXO, S_IXGRP, S_IXOTH, S_IXUSR, SIGCHLD, SIGCONT, SIGINT, SIGTERM, SIGTTIN,
    SIGTTOU, SIGUSR1, SIGUSR2, WAIT_ANY, WNOHANG, WUNTRACED, mode_t, pid_t, sa_family_t, size_t, sockaddr,
    sockaddr_un, socklen_t, stat, time_t, timespec, timeval, u_int, uint64_t,
};
use crate::platform::libc_bindings::{
    __errno_location, bind, chmod, close, exit, fprintf, free, gettimeofday, kill, killpg, libc_stat as stat,
    listen, malloc_trim, memset, socket, stderr, strerror, strlcpy, strsignal, time, umask, unlink, waitpid,
};
use crate::platform::xmalloc::{xasprintf, xstrdup};
use crate::terminal::input_keys::input_key_build;
use crate::terminal::tty::tty_create_log;
use crate::terminal::utf8::utf8_update_width_cache;
use crate::ui::prompt_history::prompt_save_history;

/// One message the server kept for `show-messages`.
///
/// The text is a C string because every reader still formats it with `%s`; the
/// number and timestamp are the other two fields `show-messages` exposes.
pub(crate) struct MessageEntry {
    pub(crate) text: CString,
    pub(crate) number: u_int,
    pub(crate) time: timeval,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct clients {
    pub tqh_first: *mut client,
    pub tqh_last: *mut *mut client,
}
pub use crate::platform::libc_bindings::ACCESSPERMS;
pub use crate::platform::libc_bindings::NULL;
pub const PANE_EXITED: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const PANE_STATUSREADY: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_IDENTIFIED: ::core::ffi::c_int = 0x40000 as ::core::ffi::c_int;
pub const CLIENT_DEFAULTSOCKET: ::core::ffi::c_int = 0x8000000 as ::core::ffi::c_int;
pub const CLIENT_NOFORK: ::core::ffi::c_int = 0x40000000 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut clients: clients = clients {
    tqh_first: ::core::ptr::null_mut::<client>(),
    tqh_last: ::core::ptr::null_mut::<*mut client>(),
};
#[unsafe(no_mangle)]
pub static mut server_proc: *mut tmuxproc = ::core::ptr::null_mut::<tmuxproc>();
static mut server_fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
static mut server_client_flags: uint64_t = 0;
static mut server_exit: ::core::ffi::c_int = 0;
#[unsafe(no_mangle)]
pub static mut marked_pane: cmd_find_state = cmd_find_state {
    flags: FindFlags::empty(),
    current: ::core::ptr::null_mut::<cmd_find_state>(),
    s: ::core::ptr::null_mut::<session>(),
    wl: ::core::ptr::null_mut::<winlink>(),
    w: ::core::ptr::null_mut::<window>(),
    wp: ::core::ptr::null_mut::<window_pane>(),
    idx: 0,
};
/// The kept messages, oldest first, and the number the next one will take.
///
/// This is the process-wide state `message_log` and `message_next` held; only
/// its representation changed. The number keeps counting across trims, so it is
/// what the eviction rule below compares against, not a position in the log.
static mut MESSAGE_LOG: VecDeque<MessageEntry> = VecDeque::new();
static mut MESSAGE_NEXT: u_int = 0;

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

    unsafe fn install(&mut self, fd: core::ffi::c_int, driver: &mut RoleDriver) {
        let listener = StdUnixListener::from_raw_fd(fd);
        listener
            .set_nonblocking(true)
            .unwrap_or_else(|_| {
                fatal(
                    b"set listener nonblocking\0"
                        .as_ptr()
                        .cast(),
                )
            });
        let listener = UnixListener::from_std(listener).unwrap_or_else(|_| {
            fatal(
                b"register server listener\0"
                    .as_ptr()
                    .cast(),
            )
        });
        let (resource, source, lease, accepted, data) = {
            let mut io = driver.io_context();
            let resource = io
                .resources_mut()
                .try_register(UnregisteredResource::listener(listener), ModelLink::Role)
                .unwrap_or_else(|_| {
                    fatal(
                        b"register listener root\0"
                            .as_ptr()
                            .cast(),
                    )
                });
            let source = io
                .resources()
                .source(resource)
                .expect("listener has no epoch");
            let lease = io
                .resources()
                .try_lease_transport(resource)
                .unwrap_or_else(|_| {
                    fatal(
                        b"lease listener root\0"
                            .as_ptr()
                            .cast(),
                    )
                });
            (resource, source, lease, io.accepted_input(), io.data_entry())
        };
        let (cancel, cancel_receiver) = watch::channel(false);
        driver
            .try_spawn_io_task(
                TaskMetadata::new(source, IoTaskKind::ListenerAccept),
                run_listener(source, lease, accepted, cancel_receiver, ResourceFlowProducer::new(source, data)),
            )
            .unwrap_or_else(|_| {
                fatal(
                    b"spawn listener task\0"
                        .as_ptr()
                        .cast(),
                )
            });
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
        server_fd = 0;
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
            fatal(
                b"server listener task failed\0"
                    .as_ptr()
                    .cast(),
            );
        }
        if server_fd == -2 {
            let fd = server_create_socket(server_client_flags, core::ptr::null_mut());
            if fd != -1 {
                self.install(fd, driver);
                server_update_socket();
            } else {
                server_fd = 0;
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
            if Some(accepted.source) != active_source || server_exit != 0 {
                accepted_count += 1;
                continue;
            }
            let c = server_client_create_connection(accepted.connection, driver);
            if server_acl_join(c) == 0 {
                (*c).exit_message = xstrdup(b"access not allowed\0".as_ptr() as *const core::ffi::c_char);
                (*c).retval = 1;
                (*c).flags |= CLIENT_EXIT as uint64_t;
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
#[unsafe(no_mangle)]
pub static mut current_time: time_t = 0;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_set_marked(mut s: *mut session, mut wl: *mut winlink, mut wp: *mut window_pane) {
    cmd_find_clear_state(&raw mut marked_pane, FindFlags::empty());
    marked_pane.s = s;
    marked_pane.wl = wl;
    if !wl.is_null() {
        marked_pane.w = (*wl).window;
    }
    marked_pane.wp = wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_clear_marked() {
    cmd_find_clear_state(&raw mut marked_pane, FindFlags::empty());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_is_marked(
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
) -> ::core::ffi::c_int {
    if s.is_null() || wl.is_null() || wp.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if marked_pane.s != s || marked_pane.wl != wl {
        return 0 as ::core::ffi::c_int;
    }
    if marked_pane.wp != wp {
        return 0 as ::core::ffi::c_int;
    }
    return server_check_marked();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_check_marked() -> ::core::ffi::c_int {
    return cmd_find_valid_state(&raw mut marked_pane);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_create_socket(
    mut flags: uint64_t,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut sa: sockaddr_un = sockaddr_un {
        sun_family: 0,
        sun_path: [0; 108],
    };
    let mut size: size_t = 0;
    let mut mask: mode_t = 0;
    let mut fd: ::core::ffi::c_int = 0;
    let mut saved_errno: ::core::ffi::c_int = 0;
    memset(
        &raw mut sa as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<sockaddr_un>(),
    );
    sa.sun_family = AF_UNIX as sa_family_t;
    size = strlcpy(
        &raw mut sa.sun_path as *mut ::core::ffi::c_char,
        socket_path,
        ::core::mem::size_of::<[::core::ffi::c_char; 108]>(),
    ) as size_t;
    if size >= ::core::mem::size_of::<[::core::ffi::c_char; 108]>() {
        *__errno_location() = ENAMETOOLONG;
    } else {
        unlink(&raw mut sa.sun_path as *mut ::core::ffi::c_char);
        fd = socket(AF_UNIX, __socket_type::SOCK_STREAM.0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
        if fd != -1 as ::core::ffi::c_int {
            if flags & CLIENT_DEFAULTSOCKET as uint64_t != 0 {
                mask = umask((S_IXUSR | S_IXGRP | S_IRWXO) as __mode_t) as mode_t;
            } else {
                mask = umask((S_IXUSR | S_IRWXG | S_IRWXO) as __mode_t) as mode_t;
            }
            if bind(
                fd,
                __CONST_SOCKADDR_ARG {
                    __sockaddr__: &raw mut sa as *mut sockaddr as *const sockaddr,
                },
                ::core::mem::size_of::<sockaddr_un>() as socklen_t,
            ) == -1 as ::core::ffi::c_int
            {
                saved_errno = *__errno_location();
                umask(mask);
                close(fd);
                *__errno_location() = saved_errno;
            } else {
                umask(mask);
                if listen(fd, 128 as ::core::ffi::c_int) == -1 as ::core::ffi::c_int {
                    saved_errno = *__errno_location();
                    close(fd);
                    *__errno_location() = saved_errno;
                } else {
                    setblocking(fd, 0 as ::core::ffi::c_int);
                    return fd;
                }
            }
        }
    }
    if !cause.is_null() {
        xasprintf(
            cause,
            b"error creating %s (%s)\0".as_ptr() as *const ::core::ffi::c_char,
            socket_path,
            strerror(*__errno_location()),
        );
    }
    return -1 as ::core::ffi::c_int;
}
unsafe fn server_arm_tidy(core: crate::app::core::CoreHandle) {
    use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};
    let order = core
        .role_deadline_order(DeadlineKind::ServerTidy)
        .unwrap_or_else(|_| {
            fatal(
                b"deadline order exhausted\0"
                    .as_ptr()
                    .cast(),
            )
        });
    core.try_arm(
        DeadlineOwner::Role,
        DeadlineKind::ServerTidy,
        order,
        tokio::time::Instant::now() + std::time::Duration::from_secs(3600),
    )
    .unwrap_or_else(|_| {
        fatal(
            b"out of memory\0"
                .as_ptr()
                .cast(),
        )
    });
}

pub(crate) unsafe fn server_handle_tidy_due(core: crate::app::core::CoreHandle) {
    let mut t: uint64_t = get_timer();
    format_tidy_jobs(core);
    malloc_trim(0 as size_t);
    log_debug(
        b"%s: took %llu milliseconds\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_tidy_event\0".as_ptr() as *const ::core::ffi::c_char,
        get_timer().wrapping_sub(t) as ::core::ffi::c_ulonglong,
    );
    server_arm_tidy(core);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_start(
    mut client: *mut tmuxproc,
    mut flags: uint64_t,
    mut lockfd: ::core::ffi::c_int,
    mut lockfile: *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut fd: ::core::ffi::c_int = 0;
    if !flags & CLIENT_NOFORK as uint64_t != 0 {
        if proc_fork_and_daemon(&raw mut fd) != 0 as ::core::ffi::c_int {
            return fd;
        }
    }
    proc_clear_signals(client, 0 as ::core::ffi::c_int);
    if let Err(error) = run_role(|| server_role_main(fd, flags, lockfd, lockfile)) {
        *__errno_location() = error
            .raw_os_error()
            .unwrap_or(EINVAL);
        fatal(b"creating Tokio server runtime failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    exit(0 as ::core::ffi::c_int);
}

async unsafe fn server_role_main(
    fd: ::core::ffi::c_int,
    flags: uint64_t,
    lockfd: ::core::ffi::c_int,
    lockfile: *mut ::core::ffi::c_char,
) {
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__start!(|| crate::runtime::trace::ROLE_SERVER);
    let mut driver = match RoleDriver::start() {
        Ok(driver) => driver,
        Err(error) => {
            *__errno_location() = error
                .raw_os_error()
                .unwrap_or(EINVAL);
            fatal(b"starting Tokio server backend failed\0".as_ptr() as *const ::core::ffi::c_char);
        }
    };
    server_client_flags = flags;
    server_proc = proc_start(b"server\0".as_ptr() as *const ::core::ffi::c_char);
    proc_set_original_signal_mask(
        server_proc as *mut crate::process::proc::tmuxproc,
        crate::runtime::bootstrap::original_mask().expect("Tokio server created outside bootstrap signal guard"),
    );
    proc_prepare_signals(server_proc as *mut crate::process::proc::tmuxproc, Some(server_signal));
    server_signal(SIGCHLD, &mut driver.io_context());
    if let Err(error) = crate::runtime::bootstrap::restore_signals() {
        *__errno_location() = error
            .raw_os_error()
            .unwrap_or(EINVAL);
        fatal(b"restoring Tokio server signals failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__ready!(|| crate::runtime::trace::ROLE_SERVER);
    if log_get_level() > 1 as ::core::ffi::c_int {
        tty_create_log();
    }
    if 0 as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
        fatal(b"pledge failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    input_key_build();
    utf8_update_width_cache();
    windows_clear();
    all_window_panes_clear();
    clients.tqh_first = ::core::ptr::null_mut::<client>();
    clients.tqh_last = &raw mut clients.tqh_first;
    sessions_clear();
    key_bindings_init();
    control_build_events();
    hooks_build_events();
    // `TAILQ_INIT` only reset the head here because the list was empty in a
    // fresh server process; clearing releases whatever a reused process holds.
    (*(&raw mut MESSAGE_LOG)).clear();
    gettimeofday(&raw mut start_time, NULL);

    let mut cause = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let listener_fd = server_create_socket(flags, &raw mut cause);
    let mut listener = ServerListenerState::empty();
    if listener_fd != -1 as ::core::ffi::c_int {
        listener.install(listener_fd, &mut driver);
        server_update_socket();
    }
    let c = if !flags & CLIENT_NOFORK as uint64_t != 0 {
        server_client_create(fd, &mut driver)
    } else {
        options_set_number(
            global_options,
            b"exit-empty\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_longlong,
        );
        ::core::ptr::null_mut()
    };
    if lockfd >= 0 as ::core::ffi::c_int {
        unlink(lockfile);
        free(lockfile as *mut ::core::ffi::c_void);
        close(lockfd);
    }
    if !cause.is_null() {
        if !c.is_null() {
            (*c).exit_message = cause;
            (*c).retval = 1 as ::core::ffi::c_int;
            (*c).flags |= CLIENT_EXIT as uint64_t;
        } else {
            fprintf(stderr, b"%s\n\0".as_ptr() as *const ::core::ffi::c_char, cause);
            exit(1 as ::core::ffi::c_int);
        }
    }

    server_arm_tidy(
        driver
            .io_context()
            .core_handle(),
    );
    server_acl_init();
    if let Err(error) = proc_loop(server_proc, &mut driver, |driver| {
        listener.drive(driver);
        server_loop(driver)
    })
    .await
    {
        *__errno_location() = error
            .raw_os_error()
            .unwrap_or(EINVAL);
        fatal(b"Tokio server role loop failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    listener.cancel(&mut driver);
    if let Err(error) = driver
        .close_pending_owners()
        .await
    {
        *__errno_location() = error
            .raw_os_error()
            .unwrap_or(EINVAL);
        fatal(
            b"closing server file and format owners failed\0"
                .as_ptr()
                .cast(),
        );
    }
    let deferred_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while driver.has_deferred_frees() {
        server_dispatch_deferred_frees(&mut driver);
        if tokio::time::Instant::now() >= deferred_deadline {
            fatal(
                b"server deferred frees did not close before shutdown deadline\0"
                    .as_ptr()
                    .cast(),
            );
        }
        tokio::task::yield_now().await;
    }
    if let Err(error) = proc_shutdown(server_proc, &mut driver).await {
        *__errno_location() = error
            .raw_os_error()
            .unwrap_or(EINVAL);
        fatal(b"flushing Tokio server role failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    prompt_save_history();
    if let Err(error) = driver
        .shutdown()
        .await
    {
        *__errno_location() = error
            .raw_os_error()
            .unwrap_or(EINVAL);
        fatal(b"joining Tokio server tasks failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    crate::process::proc::proc_free(server_proc);
    server_proc = core::ptr::null_mut();
    crate::app::driver::record_shutdown_completed();
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__stop!(|| ());
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__stopped!(|| ());
}
unsafe fn server_loop(driver: &mut RoleDriver) -> ::core::ffi::c_int {
    let mut format_remaining = driver.format_start_turn_cutoff();
    let mut file_remaining = driver.file_done_turn_cutoff();
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut items: u_int = 0;
    server_dispatch_deferred_frees(driver);
    current_time = time(::core::ptr::null_mut::<time_t>());
    server_client_dispatch_tty(driver);
    job_dispatch(driver);
    endpoint_dispatch(driver);
    crate::mux::window::window_pane_lifecycle_dispatch(&mut driver.io_context());
    format_job_dispatch(driver, &mut format_remaining);
    file_dispatch(driver, &mut file_remaining);
    loop {
        items = cmdq_next(::core::ptr::null_mut::<client>(), &mut driver.io_context());
        c = clients.tqh_first;
        while !c.is_null() {
            if (*c).flags & CLIENT_IDENTIFIED as uint64_t != 0 && (*c).flags & CLIENT_DEAD as uint64_t == 0 {
                items = items.wrapping_add(cmdq_next(c, &mut driver.io_context()));
            }
            c = (*c)
                .entry
                .tqe_next;
        }
        if items == 0 as u_int {
            break;
        }
    }
    server_client_loop(driver);
    crate::mux::window::window_pane_lifecycle_dispatch(&mut driver.io_context());
    crate::control::control_lifecycle_dispatch(&mut driver.io_context());
    control_dispatch();
    if driver.has_pending_file_done() || driver.has_pending_format_start() {
        driver
            .io_context()
            .request_core_turn();
    }
    if options_get_number(global_options, b"exit-empty\0".as_ptr() as *const ::core::ffi::c_char) == 0
        && server_exit == 0
    {
        return 0 as ::core::ffi::c_int;
    }
    if options_get_number(global_options, b"exit-unattached\0".as_ptr() as *const ::core::ffi::c_char) == 0 {
        if sessions_empty() == 0 {
            return 0 as ::core::ffi::c_int;
        }
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !(*c)
            .session
            .is_null()
        {
            return 0 as ::core::ffi::c_int;
        }
        c = (*c)
            .entry
            .tqe_next;
    }
    cmd_wait_for_flush();
    if !clients
        .tqh_first
        .is_null()
    {
        return 0 as ::core::ffi::c_int;
    }
    if job_still_running(&driver.io_context()) != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if driver.has_pending_file_done() || driver.has_pending_format_start() {
        return 0 as ::core::ffi::c_int;
    }
    if driver.has_deferred_frees() {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}

unsafe fn server_dispatch_deferred_frees(driver: &mut RoleDriver) {
    driver.dispatch_deferred_free_turn(|io, deferred| unsafe {
        match deferred {
            crate::app::core::DeferredFree::Client(key) => {
                let client = io
                    .core_handle()
                    .with_registry(|registry| registry.client(key));
                if let Some(client) = client {
                    crate::app::server_client::server_client_free_deferred(client.as_ptr());
                }
            }
            crate::app::core::DeferredFree::Session(key) => {
                let session = io
                    .core_handle()
                    .with_registry(|registry| {
                        registry
                            .session_mut(key)
                            .map(|session| session as *mut session)
                    });
                if let Some(session) = session {
                    crate::mux::session::session_free_deferred(session);
                }
            }
        }
    });
}
unsafe extern "C" fn server_send_exit() {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut c1: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut s1: *mut session = ::core::ptr::null_mut::<session>();
    cmd_wait_for_flush();
    c = clients.tqh_first;
    while !c.is_null() && {
        c1 = (*c)
            .entry
            .tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if (*c).flags & CLIENT_SUSPENDED as uint64_t != 0 {
            server_client_lost(c);
        } else {
            (*c).flags |= CLIENT_EXIT as uint64_t;
            (*c).exit_type = crate::app::server_client::C2Rust_Unnamed_34::CLIENT_EXIT_SHUTDOWN;
        }
        (*c).session = ::core::ptr::null_mut::<session>();
        c = c1;
    }
    s = sessions_first();
    while !s.is_null() && {
        s1 = sessions_next(s);
        1 as ::core::ffi::c_int != 0
    } {
        session_destroy(
            s,
            1 as ::core::ffi::c_int,
            b"server_send_exit\0".as_ptr() as *const ::core::ffi::c_char,
        );
        s = s1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_update_socket() {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    static mut last: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let mut n: ::core::ffi::c_int = 0;
    let mut mode: ::core::ffi::c_int = 0;
    let mut sb: stat = stat {
        st_dev: 0,
        st_ino: 0,
        st_nlink: 0,
        st_mode: 0,
        st_uid: 0,
        st_gid: 0,
        __pad0: 0,
        st_rdev: 0,
        st_size: 0,
        st_blksize: 0,
        st_blocks: 0,
        st_atim: timespec {
            tv_sec: 0,
            tv_nsec: 0,
        },
        st_mtim: timespec {
            tv_sec: 0,
            tv_nsec: 0,
        },
        st_ctim: timespec {
            tv_sec: 0,
            tv_nsec: 0,
        },
        __glibc_reserved: [0; 3],
    };
    n = 0 as ::core::ffi::c_int;
    s = sessions_first();
    while !s.is_null() {
        if (*s).attached != 0 as u_int {
            n += 1;
            break;
        } else {
            s = sessions_next(s);
        }
    }
    if n != last {
        last = n;
        if stat(socket_path, &raw mut sb) != 0 as ::core::ffi::c_int {
            return;
        }
        mode = (sb.st_mode & ACCESSPERMS as __mode_t) as ::core::ffi::c_int;
        if n != 0 as ::core::ffi::c_int {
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
        chmod(socket_path, mode as __mode_t);
    }
}
unsafe fn server_signal(mut sig: ::core::ffi::c_int, io: &mut crate::app::driver::IoContext<'_>) {
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_signal\0".as_ptr() as *const ::core::ffi::c_char,
        strsignal(sig),
    );
    match sig {
        SIGINT | SIGTERM => {
            server_exit = 1 as ::core::ffi::c_int;
            server_send_exit();
        }
        SIGCHLD => {
            server_child_signal(io);
        }
        SIGUSR1 => {
            server_fd = -2;
        }
        SIGUSR2 => {
            proc_toggle_log(server_proc);
        }
        _ => {}
    };
}
unsafe fn server_child_signal(io: &mut crate::app::driver::IoContext<'_>) {
    let mut status: ::core::ffi::c_int = 0;
    let mut pid: pid_t = 0;
    loop {
        pid = waitpid(WAIT_ANY, &raw mut status, WNOHANG | WUNTRACED) as pid_t;
        match pid {
            -1 => {
                if *__errno_location() == ECHILD {
                    return;
                }
                fatal(b"waitpid failed\0".as_ptr() as *const ::core::ffi::c_char);
            }
            0 => return,
            _ => {}
        }
        if status & 0xff as ::core::ffi::c_int == 0x7f as ::core::ffi::c_int {
            server_child_stopped(pid, status, io);
        } else if status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int
            || ((status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int) as ::core::ffi::c_schar
                as ::core::ffi::c_int
                >> 1 as ::core::ffi::c_int
                > 0 as ::core::ffi::c_int
        {
            server_child_exited(pid, status, io);
        }
    }
}
unsafe fn server_child_exited(
    mut pid: pid_t,
    mut status: ::core::ffi::c_int,
    io: &mut crate::app::driver::IoContext<'_>,
) {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut w1: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    w = windows_first();
    while !w.is_null() && {
        w1 = windows_next(w);
        1 as ::core::ffi::c_int != 0
    } {
        wp = (*w)
            .panes
            .tqh_first;
        while !wp.is_null() {
            if (*wp).pid == pid {
                (*wp).status = status;
                (*wp).flags |= PANE_STATUSREADY;
                log_debug(
                    b"%%%u exited\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp)
                        .id
                        .get(),
                );
                (*wp).flags |= PANE_EXITED;
                window_pane_wait_finish(wp);
                spawn_editor_finish(wp);
                if window_pane_destroy_ready(wp) != 0 {
                    server_destroy_pane(wp, 1 as ::core::ffi::c_int);
                }
                break;
            } else {
                wp = (*wp)
                    .entry
                    .tqe_next;
            }
        }
        w = w1;
    }
    job_check_died(io, pid, status);
}
unsafe fn server_child_stopped(
    mut pid: pid_t,
    mut status: ::core::ffi::c_int,
    io: &mut crate::app::driver::IoContext<'_>,
) {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int == SIGTTIN
        || (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int == SIGTTOU
    {
        return;
    }
    w = windows_first();
    while !w.is_null() {
        wp = (*w)
            .panes
            .tqh_first;
        while !wp.is_null() {
            if (*wp).pid == pid {
                if killpg(pid, SIGCONT) != 0 as ::core::ffi::c_int {
                    kill(pid, SIGCONT);
                }
            }
            wp = (*wp)
                .entry
                .tqe_next;
        }
        w = windows_next(w);
    }
    job_check_died(io, pid, status);
}
/// Records one message in the server log, then drops whatever `message-limit`
/// no longer covers.
///
/// The message is assembled in full before it is stored, the way `xvasprintf`
/// produced it, and it ends at its first NUL because every reader still formats
/// it with `%s`. A refused allocation is fatal for the same reason it was in C:
/// there is no partial message worth keeping, and an abandoned one never enters
/// the log.
pub(crate) unsafe fn server_add_message(build: impl FnOnce(&mut ByteWriter)) {
    let text = build_c_string_or_fatal(build);
    log_debug(b"message: %s\0".as_ptr() as *const ::core::ffi::c_char, text.as_ptr());

    let mut time = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    gettimeofday(&raw mut time, NULL);

    let number = MESSAGE_NEXT;
    MESSAGE_NEXT = MESSAGE_NEXT.wrapping_add(1);

    let log = &mut *(&raw mut MESSAGE_LOG);
    if log
        .try_reserve(1)
        .is_err()
    {
        // `xcalloc` allocated one entry here and reported the bytes it asked
        // for; the native log reports the entry it could not add.
        *__errno_location() = ENOMEM;
        fatal(
            b"xcalloc: allocating %zu bytes\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<MessageEntry>(),
        );
    }
    log.push_back(MessageEntry {
        text,
        number,
        time,
    });

    server_trim_messages(log);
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
unsafe fn server_trim_messages(log: &mut VecDeque<MessageEntry>) {
    let limit =
        options_get_number(global_options, b"message-limit\0".as_ptr() as *const ::core::ffi::c_char) as u_int;

    while let Some(oldest) = log.front() {
        if oldest
            .number
            .wrapping_add(limit)
            >= MESSAGE_NEXT
        {
            break;
        }
        log.pop_front();
    }
}

/// The kept messages, newest first, which is the order `show-messages` prints.
///
/// # Safety
/// The items borrow the process-wide log, so nothing may add or drop a message
/// while the iterator is alive.
pub(crate) unsafe fn server_messages_newest_first() -> impl Iterator<Item = &'static MessageEntry> {
    (*(&raw const MESSAGE_LOG))
        .iter()
        .rev()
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
        use crate::app::tmux::global_options;
        use crate::config::options::{
            options_create, options_default, options_free, options_search, options_set_number,
        };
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
        }

        impl MessageLog {
            pub(crate) unsafe fn new(limit: ::core::ffi::c_longlong, first_number: u_int) -> Self {
                let guard = global_options_guard();

                assert!(global_options.is_null(), "another test left server options behind",);
                global_options = options_create(::core::ptr::null_mut());
                let entry = options_search(c"message-limit".as_ptr());
                assert!(!entry.is_null(), "message-limit is not a known option");
                assert!(!options_default(global_options, entry).is_null());

                (*(&raw mut MESSAGE_LOG)).clear();
                MESSAGE_NEXT = first_number;

                let log = Self {
                    _guard: guard,
                };
                log.set_limit(limit);
                log
            }

            fn set_limit(&self, limit: ::core::ffi::c_longlong) {
                unsafe { options_set_number(global_options, c"message-limit".as_ptr(), limit) };
            }

            /// The stored messages as the bytes and numbers a reader sees, oldest first.
            pub(crate) fn stored(&self) -> Vec<(Vec<u8>, u_int)> {
                unsafe { &*(&raw const MESSAGE_LOG) }
                    .iter()
                    .map(|message| {
                        (
                            message
                                .text
                                .as_bytes()
                                .to_vec(),
                            message.number,
                        )
                    })
                    .collect()
            }

            /// The same messages in the order `show-messages` prints them.
            fn newest_first(&self) -> Vec<(Vec<u8>, u_int)> {
                unsafe { server_messages_newest_first() }
                    .map(|message| {
                        (
                            message
                                .text
                                .as_bytes()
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

        impl Drop for MessageLog {
            fn drop(&mut self) {
                unsafe {
                    (*(&raw mut MESSAGE_LOG)).clear();
                    MESSAGE_NEXT = 0;
                    options_free(global_options);
                    global_options = ::core::ptr::null_mut();
                }
            }
        }

        fn owned(text: &[u8], number: u_int) -> (Vec<u8>, u_int) {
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
            let log = unsafe { MessageLog::new(3, u_int::MAX - 1) };

            // (MAX - 1) + 3 wraps to 1, which is not >= MAX, so the new message goes.
            log.add(b"before wrap");
            assert!(
                log.stored()
                    .is_empty(),
                "the wrapped comparison kept a message it drops in C",
            );

            // Now the counter itself wraps to 0 and the sum lands ahead of it again.
            log.add(b"at wrap");
            assert_eq!(log.stored(), vec![owned(b"at wrap", u_int::MAX)]);

            log.add(b"after wrap");
            assert_eq!(log.stored(), vec![owned(b"at wrap", u_int::MAX), owned(b"after wrap", 0)],);
        }

        /// The message is an arbitrary byte string: it reached the log through `%s`,
        /// which never required UTF-8.
        #[test]
        fn a_message_keeps_its_raw_bytes() {
            let log = unsafe { MessageLog::new(1000, 0) };

            log.add(b"broken \xff\xfe utf-8");

            assert_eq!(log.stored(), vec![owned(b"broken \xff\xfe utf-8", 0)]);
        }

        /// `xvasprintf` produced a C string and every reader still formats it with
        /// `%s`, so a message ends at its first NUL rather than carrying bytes no
        /// reader could reach.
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

            let recorded = unsafe { &*(&raw const MESSAGE_LOG) }[0].time;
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
            probe
                .capacity()
                .checked_mul(size_of::<MessageEntry>())
                .expect("message log reserve size overflow")
        }

        #[test]
        fn message_allocation_failure_exits_like_fatal() {
            // `xvasprintf` is what the fixed C tmux reported for this same failure.
            prove_fatal("server-message", MESSAGE_SIZE, "fatal: Cannot allocate memory: xvasprintf");
        }

        /// `try_build_c_string` copies the assembled bytes into a second, independent
        /// NUL-terminated buffer. Failing that reservation is a different allocation
        /// from the ByteWriter that built the message.
        #[test]
        fn nul_buffer_allocation_failure_exits_like_fatal() {
            prove_fatal("server-message-nul", MESSAGE_SIZE + 1, "fatal: Cannot allocate memory: xvasprintf");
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
            unsafe {
                log_add_level();
                log_open(c"server-message-allocation".as_ptr());
            }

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
