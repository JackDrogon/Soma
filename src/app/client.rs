use crate::src::platform::libc_bindings::{
    __errno_location, cfgetispeed, cfgetospeed, cfmakeraw, cfsetispeed, cfsetospeed, close,
    closefrom, connect, dup, environ, execl, fflush, flock, fprintf, free, getenv, getpid, getppid,
    intptr_t, isatty, kill, libc_sigaction as sigaction, memcpy, memset, open, printf, setenv, sigemptyset,
    stderr, stdout, strerror, strlcpy, strlen, strsignal, system, tcgetattr, tcsetattr, ttyname,
    socket, unlink, waitpid,
};
use crate::src::process::proc::{
    proc_activate_signals, proc_prepare_signals, proc_restore_signal_mask,
    proc_set_original_signal_mask,
};
use crate::src::environment::{environ, environ_free};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::grid::{
    grid, grid_cell, grid_cell_entry, grid_extd_entry, grid_line, osc133_data, utf8_char,
    utf8_data,
};
pub use crate::src::terminal::screen::{
    progress_bar, progress_bar_state, screen, screen_cursor_style, screen_sel, screen_titles,
};
pub use crate::src::app::server_client::{
    client, client_file, client_file_cb, client_files, client_theme, input_requests, key_event,
    mouse_event, overlay_check_cb, overlay_draw_cb, overlay_free_cb, overlay_key_cb,
    overlay_mode_cb, overlay_resize_cb,
};
pub use crate::src::mux::session::session;
pub use crate::src::ui::status::status_line;
pub use crate::src::terminal::style::{
    style, style_align, style_default_type, style_line_entry, style_list, style_range,
    style_range_type, style_ranges,
};
pub use crate::src::terminal::tty::{tty, tty_term};
pub use crate::src::mux::window::{
    colour_palette, layout_cell, layout_cells, layout_geometry, layout_type, visible_range,
    visible_ranges, winlink, winlink_stack, winlinks, window, window_pane, window_pane_offset,
    window_pane_resize, window_pane_resizes, window_panes,
};
unsafe extern "C" {
    pub type args;
    pub type tmuxpeer;
    pub type hyperlinks;
    pub type screen_write_cline;
    pub type options;
    pub type menu_data;
    pub type window_pane_prompt;
    pub type prompt;
    pub type format_tree;
    pub type cmdq_item;
    pub type input_ctx;
    pub type spawn_editor_state;
    pub type cmds;
    pub type input_request;
    pub type redraw_scene;
    pub type tty_key;
    pub type tty_code;
    pub type format_job_tree;
    pub type control_state;
    pub type cmdq_list;
    pub type tmuxproc;
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    static mut global_s_options: *mut options;
    static mut global_w_options: *mut options;
    static mut global_environ: *mut environ;
    static mut socket_path: *const ::core::ffi::c_char;
    static mut shell_command: *const ::core::ffi::c_char;
    static mut ptm_fd: ::core::ffi::c_int;
    unsafe fn setblocking(_: ::core::ffi::c_int, _: ::core::ffi::c_int);
    unsafe fn shell_argv0(
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn find_cwd() -> *const ::core::ffi::c_char;
    unsafe fn find_home() -> *const ::core::ffi::c_char;
    unsafe fn proc_send(
        _: *mut tmuxpeer,
        _: msgtype,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_void,
        _: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn proc_start(_: *const ::core::ffi::c_char) -> *mut tmuxproc;
    unsafe fn proc_loop(
        _: *mut tmuxproc,
        _: Option<unsafe extern "C" fn() -> ::core::ffi::c_int>,
    );
    unsafe fn proc_exit(_: *mut tmuxproc);
    unsafe fn proc_clear_signals(_: *mut tmuxproc, _: ::core::ffi::c_int);
    unsafe fn proc_add_peer(
        _: *mut tmuxproc,
        _: ::core::ffi::c_int,
        _: Option<unsafe extern "C" fn(*mut imsg, *mut ::core::ffi::c_void) -> ()>,
        _: *mut ::core::ffi::c_void,
    ) -> *mut tmuxpeer;
    unsafe fn proc_flush_peer(_: *mut tmuxpeer);
    unsafe fn options_free(_: *mut options);
    unsafe fn tty_term_read_list(
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *mut *mut *mut ::core::ffi::c_char,
        _: *mut u_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn tty_term_free_list(_: *mut *mut ::core::ffi::c_char, _: u_int);
    unsafe fn args_from_vector(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut args_value;
    unsafe fn args_free_values(_: *mut args_value, _: u_int);
    unsafe fn cmd_pack_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
        _: *mut ::core::ffi::c_char,
        _: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_list_free(_: *mut cmd_list);
    unsafe fn cmd_list_any_have(
        _: *mut cmd_list,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_parse_from_arguments(
        _: *mut args_value,
        _: u_int,
        _: *mut cmd_parse_input,
    ) -> *mut cmd_parse_result;
    unsafe fn file_write_left(_: *mut client_files) -> ::core::ffi::c_int;
    unsafe fn file_write_open(
        _: *mut client_files,
        _: *mut tmuxpeer,
        _: *mut imsg,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: client_file_cb,
        _: *mut ::core::ffi::c_void,
    );
    unsafe fn file_write_data(_: *mut client_files, _: *mut imsg);
    unsafe fn file_write_close(_: *mut client_files, _: *mut imsg);
    unsafe fn file_read_open(
        _: *mut client_files,
        _: *mut tmuxpeer,
        _: *mut imsg,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: client_file_cb,
        _: *mut ::core::ffi::c_void,
    );
    unsafe fn file_read_cancel(_: *mut client_files, _: *mut imsg);
    unsafe fn server_start(
        _: *mut tmuxproc,
        _: uint64_t,
        _: ::core::ffi::c_int,
        _: *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn control_wait_exit(_: ::core::ffi::c_int);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::src::platform::libc_bindings::{
    _IO_FILE, _IO_codecvt, _IO_lock_t, _IO_marker, _IO_wide_data, FILE,
    __CONST_SOCKADDR_ARG, __clock_t, __off_t, __off64_t, __pid_t, __sighandler_t, __sigset_t,
    __sigval_t, __socklen_t, __socket_type, __suseconds_t, __time_t, __u_char, __u_int,
    __u_short, __uid_t, __uint32_t, __uint64_t, cc_t, in6_addr,
    in6_addr_value as C2Rust_Unnamed, in_addr, in_addr_t, in_port_t, pid_t, sa_family_t,
    sigaction, sigaction_handler as C2Rust_Unnamed_10, siginfo_addr_bounds as C2Rust_Unnamed_5,
    siginfo_fault_bounds as C2Rust_Unnamed_4, siginfo_fields as C2Rust_Unnamed_0,
    siginfo_kill_fields as C2Rust_Unnamed_9, siginfo_rt_fields as C2Rust_Unnamed_7,
    siginfo_sigchld_fields as C2Rust_Unnamed_6, siginfo_sigfault_fields as C2Rust_Unnamed_3,
    siginfo_sigpoll_fields as C2Rust_Unnamed_2, siginfo_sigsys_fields as C2Rust_Unnamed_1,
    siginfo_t, siginfo_timer_fields as C2Rust_Unnamed_8, sigset_t, sigval, size_t, sockaddr,
    sockaddr_at, sockaddr_ax25, sockaddr_dl, sockaddr_eon, sockaddr_in, sockaddr_in6,
    sockaddr_inarp, sockaddr_ipx, sockaddr_iso, sockaddr_ns, sockaddr_un, sockaddr_x25,
    socklen_t, speed_t, ssize_t, tcflag_t, termios,
    termios_input_speed as C2Rust_Unnamed_12, termios_output_speed as C2Rust_Unnamed_11,
    time_t, timeval, u_char, u_int, u_short, uint16_t, uint32_t, uint64_t, uint8_t,
};
pub use crate::runtime::{bufferevent, bufferevent_data_cb, bufferevent_event_cb, evbuffer, evbuffer_eol_style, event};
pub use crate::src::platform::libc_bindings::bitstr_t;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct ibuf {
    pub entry: C2Rust_Unnamed_22,
    pub buf: *mut ::core::ffi::c_uchar,
    pub size: size_t,
    pub max: size_t,
    pub wpos: size_t,
    pub rpos: size_t,
    pub fd: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_22 {
    pub tqe_next: *mut ibuf,
    pub tqe_prev: *mut *mut ibuf,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct imsg_hdr {
    pub r#type: uint32_t,
    pub len: uint32_t,
    pub peerid: uint32_t,
    pub pid: uint32_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct imsg {
    pub hdr: imsg_hdr,
    pub data: *mut ::core::ffi::c_void,
    pub buf: *mut ibuf,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct msgtype(pub ::core::ffi::c_uint);
impl msgtype {
    pub const MSG_VERSION: Self = Self(12);
    pub const MSG_IDENTIFY_FLAGS: Self = Self(100);
    pub const MSG_IDENTIFY_TERM: Self = Self(101);
    pub const MSG_IDENTIFY_TTYNAME: Self = Self(102);
    pub const MSG_IDENTIFY_OLDCWD: Self = Self(103);
    pub const MSG_IDENTIFY_STDIN: Self = Self(104);
    pub const MSG_IDENTIFY_ENVIRON: Self = Self(105);
    pub const MSG_IDENTIFY_DONE: Self = Self(106);
    pub const MSG_IDENTIFY_CLIENTPID: Self = Self(107);
    pub const MSG_IDENTIFY_CWD: Self = Self(108);
    pub const MSG_IDENTIFY_FEATURES: Self = Self(109);
    pub const MSG_IDENTIFY_STDOUT: Self = Self(110);
    pub const MSG_IDENTIFY_LONGFLAGS: Self = Self(111);
    pub const MSG_IDENTIFY_TERMINFO: Self = Self(112);
    pub const MSG_COMMAND: Self = Self(200);
    pub const MSG_DETACH: Self = Self(201);
    pub const MSG_DETACHKILL: Self = Self(202);
    pub const MSG_EXIT: Self = Self(203);
    pub const MSG_EXITED: Self = Self(204);
    pub const MSG_EXITING: Self = Self(205);
    pub const MSG_LOCK: Self = Self(206);
    pub const MSG_READY: Self = Self(207);
    pub const MSG_RESIZE: Self = Self(208);
    pub const MSG_SHELL: Self = Self(209);
    pub const MSG_SHUTDOWN: Self = Self(210);
    pub const MSG_OLDSTDERR: Self = Self(211);
    pub const MSG_OLDSTDIN: Self = Self(212);
    pub const MSG_OLDSTDOUT: Self = Self(213);
    pub const MSG_SUSPEND: Self = Self(214);
    pub const MSG_UNLOCK: Self = Self(215);
    pub const MSG_WAKEUP: Self = Self(216);
    pub const MSG_EXEC: Self = Self(217);
    pub const MSG_FLAGS: Self = Self(218);
    pub const MSG_READ_OPEN: Self = Self(300);
    pub const MSG_READ: Self = Self(301);
    pub const MSG_READ_DONE: Self = Self(302);
    pub const MSG_WRITE_OPEN: Self = Self(303);
    pub const MSG_WRITE: Self = Self(304);
    pub const MSG_WRITE_READY: Self = Self(305);
    pub const MSG_WRITE_CLOSE: Self = Self(306);
    pub const MSG_READ_CANCEL: Self = Self(307);
    pub const MSG_WRITE_DONE: Self = Self(308);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_command {
    pub argc: ::core::ffi::c_int,
}
pub type key_code = ::core::ffi::c_ulonglong;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_40 {
    pub tqh_first: *mut window_mode_entry,
    pub tqh_last: *mut *mut window_mode_entry,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_mode_entry {
    pub wp: *mut window_pane,
    pub swp: *mut window_pane,
    pub mode: *const window_mode,
    pub data: *mut ::core::ffi::c_void,
    pub screen: *mut screen,
    pub prefix: u_int,
    pub kill: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_41,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_41 {
    pub tqe_next: *mut window_mode_entry,
    pub tqe_prev: *mut *mut window_mode_entry,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_mode {
    pub name: *const ::core::ffi::c_char,
    pub default_format: *const ::core::ffi::c_char,
    pub flags: ::core::ffi::c_int,
    pub init: Option<
        unsafe extern "C" fn(
            *mut window_mode_entry,
            *mut cmdq_item,
            *mut cmd_find_state,
            *mut args,
        ) -> *mut screen,
    >,
    pub free: Option<unsafe extern "C" fn(*mut window_mode_entry) -> ()>,
    pub resize: Option<unsafe extern "C" fn(*mut window_mode_entry, u_int, u_int) -> ()>,
    pub update: Option<unsafe extern "C" fn(*mut window_mode_entry) -> ()>,
    pub style_changed: Option<unsafe extern "C" fn(*mut window_mode_entry) -> ()>,
    pub key: Option<
        unsafe extern "C" fn(
            *mut window_mode_entry,
            *mut client,
            *mut session,
            *mut winlink,
            key_code,
            *mut mouse_event,
        ) -> (),
    >,
    pub key_table: Option<
        unsafe extern "C" fn(*mut window_mode_entry) -> *const ::core::ffi::c_char,
    >,
    pub command: Option<
        unsafe extern "C" fn(
            *mut window_mode_entry,
            *mut client,
            *mut session,
            *mut winlink,
            *mut args,
            *mut mouse_event,
        ) -> (),
    >,
    pub formats: Option<
        unsafe extern "C" fn(*mut window_mode_entry, *mut format_tree) -> (),
    >,
    pub get_screen: Option<unsafe extern "C" fn(*mut window_mode_entry) -> *mut screen>,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct key_table {
    pub name: *const ::core::ffi::c_char,
    pub activity_time: timeval,
    pub key_bindings: key_bindings,
    pub default_key_bindings: key_bindings,
    pub references: u_int,
    pub entry: C2Rust_Unnamed_44,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_44 {
    pub rbe_left: *mut key_table,
    pub rbe_right: *mut key_table,
    pub rbe_parent: *mut key_table,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct key_bindings {
    pub rbh_root: *mut key_binding,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct key_binding {
    pub key: key_code,
    pub cmdlist: *mut cmd_list,
    pub note: *const ::core::ffi::c_char,
    pub tablename: *const ::core::ffi::c_char,
    pub flags: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_45,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_45 {
    pub rbe_left: *mut key_binding,
    pub rbe_right: *mut key_binding,
    pub rbe_parent: *mut key_binding,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_list {
    pub references: ::core::ffi::c_int,
    pub group: u_int,
    pub list: *mut cmds,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct args_type(pub ::core::ffi::c_uint);
impl args_type {
    pub const ARGS_NONE: Self = Self(0);
    pub const ARGS_STRING: Self = Self(1);
    pub const ARGS_COMMANDS: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_value {
    pub r#type: args_type,
    pub c2rust_unnamed: C2Rust_Unnamed_49,
    pub cached: *mut ::core::ffi::c_char,
    pub entry: C2Rust_Unnamed_48,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_48 {
    pub tqe_next: *mut args_value,
    pub tqe_prev: *mut *mut args_value,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_49 {
    pub string: *mut ::core::ffi::c_char,
    pub cmdlist: *mut cmd_list,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmd_parse_status(pub ::core::ffi::c_uint);
impl cmd_parse_status {
    pub const CMD_PARSE_ERROR: Self = Self(0);
    pub const CMD_PARSE_SUCCESS: Self = Self(1);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_result {
    pub status: cmd_parse_status,
    pub cmdlist: *mut cmd_list,
    pub error: *mut ::core::ffi::c_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_parse_input {
    pub flags: ::core::ffi::c_int,
    pub file: *const ::core::ffi::c_char,
    pub line: u_int,
    pub item: *mut cmdq_item,
    pub c: *mut client,
    pub fs: cmd_find_state,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_50(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_50 {
    pub const CLIENT_EXIT_NONE: Self = Self(0);
    pub const CLIENT_EXIT_DETACHED: Self = Self(1);
    pub const CLIENT_EXIT_DETACHED_HUP: Self = Self(2);
    pub const CLIENT_EXIT_LOST_TTY: Self = Self(3);
    pub const CLIENT_EXIT_TERMINATED: Self = Self(4);
    pub const CLIENT_EXIT_LOST_SERVER: Self = Self(5);
    pub const CLIENT_EXIT_EXITED: Self = Self(6);
    pub const CLIENT_EXIT_SERVER_EXITED: Self = Self(7);
    pub const CLIENT_EXIT_MESSAGE_PROVIDED: Self = Self(8);
}
pub use crate::src::platform::libc_bindings::{
    AF_UNIX, CREAD, CS8, EAGAIN, ECHILD, ECONNREFUSED, EINTR, EINVAL, ENAMETOOLONG, ENOENT, HUPCL,
    ICRNL, IXANY, LOCK_EX, LOCK_NB, ONLCR, OPOST, O_CREAT, O_WRONLY, PF_LOCAL, PF_UNIX,
    SA_RESTART, SIGHUP, SIGCHLD, SIGCONT, SIGTERM, SIGTSTP, SIGWINCH, SIG_DFL, STDERR_FILENO,
    STDIN_FILENO, STDOUT_FILENO, TCSAFLUSH, TCSANOW, VMIN, VTIME, WAIT_ANY, WNOHANG,
};
pub use crate::src::platform::libc_bindings::NULL;
pub const IMSG_HEADER_SIZE: usize = ::core::mem::size_of::<imsg_hdr>();
pub const MAX_IMSGSIZE: ::core::ffi::c_int = 16384 as ::core::ffi::c_int;
pub const PROTOCOL_VERSION: ::core::ffi::c_int = 8 as ::core::ffi::c_int;
pub const CMD_STARTSERVER: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CLIENT_LOGIN: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CLIENT_NOSTARTSERVER: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_CONTROLCONTROL: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const CLIENT_STARTSERVER: ::core::ffi::c_int = 0x10000000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL_WAITEXIT: ::core::ffi::c_ulonglong = 0x200000000
    as ::core::ffi::c_ulonglong;
pub const CLIENT_WRITE_ACK: ::core::ffi::c_ulonglong = 0x4000000000
    as ::core::ffi::c_ulonglong;
static mut client_proc: *mut tmuxproc = ::core::ptr::null_mut::<tmuxproc>();
static mut client_peer: *mut tmuxpeer = ::core::ptr::null_mut::<tmuxpeer>();
static mut client_flags: uint64_t = 0;
static mut client_suspended: ::core::ffi::c_int = 0;
static mut client_exitreason: C2Rust_Unnamed_50 = C2Rust_Unnamed_50::CLIENT_EXIT_NONE;
static mut client_exitflag: ::core::ffi::c_int = 0;
static mut client_exitval: ::core::ffi::c_int = 0;
static mut client_exittype: msgtype = msgtype(0);
static mut client_exitsession: *const ::core::ffi::c_char = ::core::ptr::null::<
    ::core::ffi::c_char,
>();
static mut client_exitmessage: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
    ::core::ffi::c_char,
>();
static mut client_execshell: *const ::core::ffi::c_char = ::core::ptr::null::<
    ::core::ffi::c_char,
>();
static mut client_execcmd: *const ::core::ffi::c_char = ::core::ptr::null::<
    ::core::ffi::c_char,
>();
static mut client_attached: ::core::ffi::c_int = 0;
static mut client_files: client_files = client_files {
    rbh_root: ::core::ptr::null_mut::<client_file>(),
};
unsafe extern "C" fn client_get_lock(
    mut lockfile: *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut lockfd: ::core::ffi::c_int = 0;
    log_debug(b"lock file is %s\0".as_ptr() as *const ::core::ffi::c_char, lockfile);
    lockfd = open(lockfile, O_WRONLY | O_CREAT, 0o600 as ::core::ffi::c_int);
    if lockfd == -1 as ::core::ffi::c_int {
        log_debug(
            b"open failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
            strerror(*__errno_location()),
        );
        return -1 as ::core::ffi::c_int;
    }
    if flock(lockfd, LOCK_EX | LOCK_NB) == -1 as ::core::ffi::c_int {
        log_debug(
            b"flock failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
            strerror(*__errno_location()),
        );
        if *__errno_location() != EAGAIN {
            return lockfd;
        }
        while flock(lockfd, LOCK_EX) == -1 as ::core::ffi::c_int
            && *__errno_location() == EINTR
        {}
        close(lockfd);
        return -2 as ::core::ffi::c_int;
    }
    log_debug(b"flock succeeded\0".as_ptr() as *const ::core::ffi::c_char);
    return lockfd;
}
unsafe extern "C" fn client_connect(
    mut path: *const ::core::ffi::c_char,
    mut flags: uint64_t,
) -> ::core::ffi::c_int {
    let mut sa: sockaddr_un = sockaddr_un {
        sun_family: 0,
        sun_path: [0; 108],
    };
    let mut size: size_t = 0;
    let mut fd: ::core::ffi::c_int = 0;
    let mut lockfd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let mut locked: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut lockfile: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    memset(
        &raw mut sa as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<sockaddr_un>(),
    );
    sa.sun_family = AF_UNIX as sa_family_t;
    size = strlcpy(
        &raw mut sa.sun_path as *mut ::core::ffi::c_char,
        path,
        ::core::mem::size_of::<[::core::ffi::c_char; 108]>(),
    ) as size_t;
    if size >= ::core::mem::size_of::<[::core::ffi::c_char; 108]>() {
        *__errno_location() = ENAMETOOLONG;
        return -1 as ::core::ffi::c_int;
    }
    log_debug(b"socket is %s\0".as_ptr() as *const ::core::ffi::c_char, path);
    '_failed: {
        loop {
            fd = socket(
                AF_UNIX,
                __socket_type::SOCK_STREAM.0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            if fd == -1 as ::core::ffi::c_int {
                return -1 as ::core::ffi::c_int;
            }
            log_debug(b"trying connect\0".as_ptr() as *const ::core::ffi::c_char);
            if connect(
                fd,
                __CONST_SOCKADDR_ARG {
                    __sockaddr__: &raw mut sa as *mut sockaddr as *const sockaddr,
                },
                ::core::mem::size_of::<sockaddr_un>() as socklen_t,
            ) != -1 as ::core::ffi::c_int
            {
                break;
            }
            log_debug(
                b"connect failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
                strerror(*__errno_location()),
            );
            if *__errno_location() != ECONNREFUSED && *__errno_location() != ENOENT {
                break '_failed;
            }
            if flags & CLIENT_NOSTARTSERVER as uint64_t != 0 {
                break '_failed;
            }
            if !flags & CLIENT_STARTSERVER as uint64_t != 0 {
                break '_failed;
            }
            close(fd);
            if locked == 0 {
                xasprintf(
                    &raw mut lockfile,
                    b"%s.lock\0".as_ptr() as *const ::core::ffi::c_char,
                    path,
                );
                lockfd = client_get_lock(lockfile);
                if lockfd < 0 as ::core::ffi::c_int {
                    log_debug(
                        b"didn't get lock (%d)\0".as_ptr() as *const ::core::ffi::c_char,
                        lockfd,
                    );
                    free(lockfile as *mut ::core::ffi::c_void);
                    lockfile = ::core::ptr::null_mut::<::core::ffi::c_char>();
                    if lockfd == -2 as ::core::ffi::c_int {
                        continue;
                    }
                }
                log_debug(
                    b"got lock (%d)\0".as_ptr() as *const ::core::ffi::c_char,
                    lockfd,
                );
                locked = 1 as ::core::ffi::c_int;
            } else {
                if lockfd >= 0 as ::core::ffi::c_int
                    && unlink(path) != 0 as ::core::ffi::c_int
                    && *__errno_location() != ENOENT
                {
                    free(lockfile as *mut ::core::ffi::c_void);
                    close(lockfd);
                    return -1 as ::core::ffi::c_int;
                }
                fd = server_start(client_proc, flags, lockfd, lockfile);
                break;
            }
        }
        if locked != 0 && lockfd >= 0 as ::core::ffi::c_int {
            free(lockfile as *mut ::core::ffi::c_void);
            close(lockfd);
        }
        setblocking(fd, 0 as ::core::ffi::c_int);
        return fd;
    }
    if locked != 0 {
        free(lockfile as *mut ::core::ffi::c_void);
        close(lockfd);
    }
    close(fd);
    return -1 as ::core::ffi::c_int;
}
unsafe extern "C" fn client_exit_message() -> *const ::core::ffi::c_char {
    static mut msg: [::core::ffi::c_char; 256] = [0; 256];
    match client_exitreason {
        C2Rust_Unnamed_50::CLIENT_EXIT_DETACHED => {
            if !client_exitsession.is_null() {
                xsnprintf(
                    &raw mut msg as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
                    b"detached (from session %s)\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    client_exitsession,
                );
                return &raw mut msg as *mut ::core::ffi::c_char;
            }
            return b"detached\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_DETACHED_HUP => {
            if !client_exitsession.is_null() {
                xsnprintf(
                    &raw mut msg as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
                    b"detached and SIGHUP (from session %s)\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    client_exitsession,
                );
                return &raw mut msg as *mut ::core::ffi::c_char;
            }
            return b"detached and SIGHUP\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_LOST_TTY => {
            return b"lost tty\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_TERMINATED => {
            return b"terminated\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_LOST_SERVER => {
            return b"server exited unexpectedly\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_EXITED => {
            return b"exited\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_SERVER_EXITED => {
            return b"server exited\0".as_ptr() as *const ::core::ffi::c_char;
        }
        C2Rust_Unnamed_50::CLIENT_EXIT_MESSAGE_PROVIDED => return client_exitmessage,
        C2Rust_Unnamed_50::CLIENT_EXIT_NONE | _ => {}
    }
    return b"unknown reason\0".as_ptr() as *const ::core::ffi::c_char;
}
unsafe extern "C" fn client_exit() {
    if file_write_left(&raw mut client_files) == 0 {
        proc_exit(client_proc);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_main(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
    mut flags: uint64_t,
    mut feat: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut data: *mut msg_command = ::core::ptr::null_mut::<msg_command>();
    let mut fd: ::core::ffi::c_int = 0;
    let mut i: ::core::ffi::c_int = 0;
    let mut ttynam: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut termname: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut cwd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ppid: pid_t = 0;
    let mut msg: msgtype = msgtype(0);
    let mut tio: termios = termios {
        c_iflag: 0,
        c_oflag: 0,
        c_cflag: 0,
        c_lflag: 0,
        c_line: 0,
        c_cc: [0; 32],
        c2rust_unnamed: C2Rust_Unnamed_12 { __ispeed: 0 },
        c2rust_unnamed_0: C2Rust_Unnamed_11 { __ospeed: 0 },
    };
    let mut saved_tio: termios = termios {
        c_iflag: 0,
        c_oflag: 0,
        c_cflag: 0,
        c_lflag: 0,
        c_line: 0,
        c_cc: [0; 32],
        c2rust_unnamed: C2Rust_Unnamed_12 { __ispeed: 0 },
        c2rust_unnamed_0: C2Rust_Unnamed_11 { __ospeed: 0 },
    };
    let mut size: size_t = 0;
    let mut caps: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut ncaps: u_int = 0 as u_int;
    let mut values: *mut args_value = ::core::ptr::null_mut::<args_value>();
    if !shell_command.is_null() {
        msg = msgtype::MSG_SHELL;
        flags |= CLIENT_STARTSERVER as uint64_t;
    } else if argc == 0 as ::core::ffi::c_int {
        msg = msgtype::MSG_COMMAND;
        flags |= CLIENT_STARTSERVER as uint64_t;
    } else {
        msg = msgtype::MSG_COMMAND;
        values = args_from_vector(argc, argv);
        pr = cmd_parse_from_arguments(
            values,
            argc as u_int,
            ::core::ptr::null_mut::<cmd_parse_input>(),
        );
        if (*pr).status.0 == cmd_parse_status::CMD_PARSE_SUCCESS.0 {
            if cmd_list_any_have((*pr).cmdlist, CMD_STARTSERVER) != 0 {
                flags |= CLIENT_STARTSERVER as uint64_t;
            }
            cmd_list_free((*pr).cmdlist);
        } else {
            free((*pr).error as *mut ::core::ffi::c_void);
        }
        args_free_values(values, argc as u_int);
        free(values as *mut ::core::ffi::c_void);
    }
    if let Err(error) = crate::runtime::bootstrap::block_signals() {
        *__errno_location() = error.raw_os_error().unwrap_or(EINVAL);
        fatal(b"blocking signals for Tokio bootstrap failed\0".as_ptr()
            as *const ::core::ffi::c_char);
    }
    client_proc = proc_start(b"client\0".as_ptr() as *const ::core::ffi::c_char);
    proc_set_original_signal_mask(
        client_proc as *mut crate::src::process::proc::tmuxproc,
        crate::runtime::bootstrap::original_mask()
            .expect("Tokio client created outside bootstrap signal guard"),
    );
    proc_prepare_signals(
        client_proc as *mut crate::src::process::proc::tmuxproc,
        Some(client_signal as unsafe extern "C" fn(::core::ffi::c_int) -> ()),
    );
    client_flags = (flags as ::core::ffi::c_ulonglong | CLIENT_WRITE_ACK) as uint64_t;
    log_debug(
        b"flags are %#llx\0".as_ptr() as *const ::core::ffi::c_char,
        client_flags as ::core::ffi::c_ulonglong,
    );
    fd = client_connect(socket_path, client_flags);
    if fd == -1 as ::core::ffi::c_int {
        if let Err(error) = crate::runtime::bootstrap::restore_signals() {
            *__errno_location() = error.raw_os_error().unwrap_or(EINVAL);
            fatal(b"restoring signals after Tokio connect failed\0".as_ptr()
                as *const ::core::ffi::c_char);
        }
        if *__errno_location() == ECONNREFUSED {
            fprintf(
                stderr,
                b"no server running on %s\n\0".as_ptr() as *const ::core::ffi::c_char,
                socket_path,
            );
        } else {
            fprintf(
                stderr,
                b"error connecting to %s (%s)\n\0".as_ptr()
                    as *const ::core::ffi::c_char,
                socket_path,
                strerror(*__errno_location()),
            );
        }
        return 1 as ::core::ffi::c_int;
    }
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__start!(|| crate::runtime::trace::ROLE_CLIENT);
    {
        if let Err(error) = crate::runtime::backend::start() {
            *__errno_location() = error.raw_os_error().unwrap_or(EINVAL);
            fatal(b"starting Tokio client backend failed\0".as_ptr()
                as *const ::core::ffi::c_char);
        }
        proc_activate_signals(client_proc as *mut crate::src::process::proc::tmuxproc);
        client_signal(SIGCHLD);
        if let Err(error) = crate::runtime::bootstrap::restore_signals() {
            *__errno_location() = error.raw_os_error().unwrap_or(EINVAL);
            fatal(b"restoring Tokio client signals failed\0".as_ptr()
                as *const ::core::ffi::c_char);
        }
    }
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__ready!(|| crate::runtime::trace::ROLE_CLIENT);
    client_peer = proc_add_peer(
        client_proc,
        fd,
        Some(
            client_dispatch
                as unsafe extern "C" fn(*mut imsg, *mut ::core::ffi::c_void) -> (),
        ),
        NULL,
    );
    cwd = find_cwd();
    if cwd.is_null()
        && {
            cwd = find_home();
            cwd.is_null()
        }
    {
        cwd = b"/\0".as_ptr() as *const ::core::ffi::c_char;
    }
    ttynam = ttyname(STDIN_FILENO);
    if ttynam.is_null() {
        ttynam = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    termname = getenv(b"TERM\0".as_ptr() as *const ::core::ffi::c_char);
    if termname.is_null() {
        termname = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    if 0 as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
        fatal(b"pledge failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if isatty(STDIN_FILENO) != 0
        && *termname as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
        && tty_term_read_list(
            termname,
            STDIN_FILENO,
            &raw mut caps,
            &raw mut ncaps,
            &raw mut cause,
        ) != 0 as ::core::ffi::c_int
    {
        fprintf(stderr, b"%s\n\0".as_ptr() as *const ::core::ffi::c_char, cause);
        free(cause as *mut ::core::ffi::c_void);
        return 1 as ::core::ffi::c_int;
    }
    if ptm_fd != -1 as ::core::ffi::c_int {
        close(ptm_fd);
    }
    options_free(global_options);
    options_free(global_s_options);
    options_free(global_w_options);
    environ_free(global_environ);
    if client_flags & CLIENT_CONTROLCONTROL as uint64_t != 0 {
        if tcgetattr(STDIN_FILENO, &raw mut saved_tio) != 0 as ::core::ffi::c_int {
            fprintf(
                stderr,
                b"tcgetattr failed: %s\n\0".as_ptr() as *const ::core::ffi::c_char,
                strerror(*__errno_location()),
            );
            return 1 as ::core::ffi::c_int;
        }
        cfmakeraw(&raw mut tio);
        tio.c_iflag = (ICRNL | IXANY) as tcflag_t;
        tio.c_oflag = (OPOST | ONLCR) as tcflag_t;
        tio.c_cflag = (CREAD | CS8 | HUPCL) as tcflag_t;
        tio.c_cc[VMIN as usize] = 1 as cc_t;
        tio.c_cc[VTIME as usize] = 0 as cc_t;
        cfsetispeed(&raw mut tio, cfgetispeed(&raw mut saved_tio as *const termios));
        cfsetospeed(&raw mut tio, cfgetospeed(&raw mut saved_tio as *const termios));
        tcsetattr(STDIN_FILENO, TCSANOW, &raw mut tio as *const termios);
    }
    client_send_identify(ttynam, termname, caps, ncaps, cwd, feat);
    tty_term_free_list(caps, ncaps);
    proc_flush_peer(client_peer);
    if msg.0 == msgtype::MSG_COMMAND.0 {
        size = 0 as size_t;
        i = 0 as ::core::ffi::c_int;
        while i < argc {
            size = size
                .wrapping_add(
                    strlen(*argv.offset(i as isize)).wrapping_add(1 as size_t),
                );
            i += 1;
        }
        if size
            > (MAX_IMSGSIZE as usize).wrapping_sub(::core::mem::size_of::<msg_command>())
        {
            fprintf(
                stderr,
                b"command too long\n\0".as_ptr() as *const ::core::ffi::c_char,
            );
            return 1 as ::core::ffi::c_int;
        }
        data = xmalloc(::core::mem::size_of::<msg_command>().wrapping_add(size))
            as *mut msg_command;
        (*data).argc = argc;
        if cmd_pack_argv(
            argc,
            argv,
            data.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_char,
            size,
        ) != 0 as ::core::ffi::c_int
        {
            fprintf(
                stderr,
                b"command too long\n\0".as_ptr() as *const ::core::ffi::c_char,
            );
            free(data as *mut ::core::ffi::c_void);
            return 1 as ::core::ffi::c_int;
        }
        size = (size as ::core::ffi::c_ulong)
            .wrapping_add(::core::mem::size_of::<msg_command>() as ::core::ffi::c_ulong)
            as size_t;
        if proc_send(
            client_peer,
            msg,
            -1 as ::core::ffi::c_int,
            data as *const ::core::ffi::c_void,
            size,
        ) != 0 as ::core::ffi::c_int
        {
            fprintf(
                stderr,
                b"failed to send command\n\0".as_ptr() as *const ::core::ffi::c_char,
            );
            free(data as *mut ::core::ffi::c_void);
            return 1 as ::core::ffi::c_int;
        }
        free(data as *mut ::core::ffi::c_void);
    } else if msg.0 == msgtype::MSG_SHELL.0 {
        proc_send(
            client_peer,
            msg,
            -1 as ::core::ffi::c_int,
            ::core::ptr::null::<::core::ffi::c_void>(),
            0 as size_t,
        );
    }
    proc_loop(client_proc, None);
    if client_exittype.0 == msgtype::MSG_EXEC.0 {
        if client_flags & CLIENT_CONTROLCONTROL as uint64_t != 0 {
            tcsetattr(STDOUT_FILENO, TCSAFLUSH, &raw mut saved_tio as *const termios);
        }
        client_exec(client_execshell, client_execcmd);
    }
    if client_attached != 0 {
        if client_exitreason.0 != C2Rust_Unnamed_50::CLIENT_EXIT_NONE.0 {
            printf(
                b"[%s]\n\0".as_ptr() as *const ::core::ffi::c_char,
                client_exit_message(),
            );
        }
        ppid = getppid() as pid_t;
        if client_exittype.0 == msgtype::MSG_DETACHKILL.0
            && ppid > 1 as ::core::ffi::c_int
        {
            kill(ppid, SIGHUP);
        }
    } else if client_flags & CLIENT_CONTROL as uint64_t != 0 {
        if client_exitreason.0 != C2Rust_Unnamed_50::CLIENT_EXIT_NONE.0 {
            printf(
                b"%%exit %s\n\0".as_ptr() as *const ::core::ffi::c_char,
                client_exit_message(),
            );
        } else {
            printf(b"%%exit\n\0".as_ptr() as *const ::core::ffi::c_char);
        }
        fflush(stdout);
        if client_flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_WAITEXIT != 0 {
            control_wait_exit(STDIN_FILENO);
        }
        if client_flags & CLIENT_CONTROLCONTROL as uint64_t != 0 {
            printf(b"\x1B\\\0".as_ptr() as *const ::core::ffi::c_char);
            fflush(stdout);
            tcsetattr(STDOUT_FILENO, TCSAFLUSH, &raw mut saved_tio as *const termios);
        }
    } else if client_exitreason.0 != C2Rust_Unnamed_50::CLIENT_EXIT_NONE.0 {
        fprintf(
            stderr,
            b"%s\n\0".as_ptr() as *const ::core::ffi::c_char,
            client_exit_message(),
        );
    }
    setblocking(STDIN_FILENO, 1 as ::core::ffi::c_int);
    setblocking(STDOUT_FILENO, 1 as ::core::ffi::c_int);
    setblocking(STDERR_FILENO, 1 as ::core::ffi::c_int);
    return client_exitval;
}
unsafe extern "C" fn client_send_identify(
    mut ttynam: *const ::core::ffi::c_char,
    mut termname: *const ::core::ffi::c_char,
    mut caps: *mut *mut ::core::ffi::c_char,
    mut ncaps: u_int,
    mut cwd: *const ::core::ffi::c_char,
    mut feat: ::core::ffi::c_int,
) {
    let mut ss: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut sslen: size_t = 0;
    let mut fd: ::core::ffi::c_int = 0;
    let mut flags: uint64_t = client_flags;
    let mut pid: pid_t = 0;
    let mut i: u_int = 0;
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_LONGFLAGS,
        -1 as ::core::ffi::c_int,
        &raw mut flags as *const ::core::ffi::c_void,
        ::core::mem::size_of::<uint64_t>(),
    );
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_LONGFLAGS,
        -1 as ::core::ffi::c_int,
        &raw mut client_flags as *const ::core::ffi::c_void,
        ::core::mem::size_of::<uint64_t>(),
    );
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_TERM,
        -1 as ::core::ffi::c_int,
        termname as *const ::core::ffi::c_void,
        strlen(termname).wrapping_add(1 as size_t),
    );
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_FEATURES,
        -1 as ::core::ffi::c_int,
        &raw mut feat as *const ::core::ffi::c_void,
        ::core::mem::size_of::<::core::ffi::c_int>(),
    );
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_TTYNAME,
        -1 as ::core::ffi::c_int,
        ttynam as *const ::core::ffi::c_void,
        strlen(ttynam).wrapping_add(1 as size_t),
    );
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_CWD,
        -1 as ::core::ffi::c_int,
        cwd as *const ::core::ffi::c_void,
        strlen(cwd).wrapping_add(1 as size_t),
    );
    i = 0 as u_int;
    while i < ncaps {
        proc_send(
            client_peer,
            msgtype::MSG_IDENTIFY_TERMINFO,
            -1 as ::core::ffi::c_int,
            *caps.offset(i as isize) as *const ::core::ffi::c_void,
            strlen(*caps.offset(i as isize)).wrapping_add(1 as size_t),
        );
        i = i.wrapping_add(1);
    }
    fd = dup(STDIN_FILENO);
    if fd == -1 as ::core::ffi::c_int {
        fatal(b"dup failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_STDIN,
        fd,
        ::core::ptr::null::<::core::ffi::c_void>(),
        0 as size_t,
    );
    fd = dup(STDOUT_FILENO);
    if fd == -1 as ::core::ffi::c_int {
        fatal(b"dup failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_STDOUT,
        fd,
        ::core::ptr::null::<::core::ffi::c_void>(),
        0 as size_t,
    );
    pid = getpid() as pid_t;
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_CLIENTPID,
        -1 as ::core::ffi::c_int,
        &raw mut pid as *const ::core::ffi::c_void,
        ::core::mem::size_of::<pid_t>(),
    );
    ss = environ;
    while !(*ss).is_null() {
        sslen = strlen(*ss).wrapping_add(1 as size_t);
        if sslen <= (MAX_IMSGSIZE as usize).wrapping_sub(IMSG_HEADER_SIZE) {
            proc_send(
                client_peer,
                msgtype::MSG_IDENTIFY_ENVIRON,
                -1 as ::core::ffi::c_int,
                *ss as *const ::core::ffi::c_void,
                sslen,
            );
        }
        ss = ss.offset(1);
    }
    proc_send(
        client_peer,
        msgtype::MSG_IDENTIFY_DONE,
        -1 as ::core::ffi::c_int,
        ::core::ptr::null::<::core::ffi::c_void>(),
        0 as size_t,
    );
}
unsafe extern "C" fn client_exec(
    mut shell: *const ::core::ffi::c_char,
    mut shellcmd: *const ::core::ffi::c_char,
) -> ! {
    let mut argv0: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    log_debug(
        b"shell %s, command %s\0".as_ptr() as *const ::core::ffi::c_char,
        shell,
        shellcmd,
    );
    argv0 = shell_argv0(
        shell,
        (client_flags & CLIENT_LOGIN as uint64_t != 0) as ::core::ffi::c_int,
    );
    setenv(
        b"SHELL\0".as_ptr() as *const ::core::ffi::c_char,
        shell,
        1 as ::core::ffi::c_int,
    );
    proc_clear_signals(client_proc, 1 as ::core::ffi::c_int);
    proc_restore_signal_mask(client_proc as *mut crate::src::process::proc::tmuxproc);
    setblocking(STDIN_FILENO, 1 as ::core::ffi::c_int);
    setblocking(STDOUT_FILENO, 1 as ::core::ffi::c_int);
    setblocking(STDERR_FILENO, 1 as ::core::ffi::c_int);
    closefrom(STDERR_FILENO + 1 as ::core::ffi::c_int);
    execl(
        shell,
        argv0,
        b"-c\0".as_ptr() as *const ::core::ffi::c_char,
        shellcmd,
        NULL as *mut ::core::ffi::c_char,
    );
    fatal(b"execl failed\0".as_ptr() as *const ::core::ffi::c_char);
}
unsafe extern "C" fn client_signal(mut sig: ::core::ffi::c_int) {
    let mut sigact: sigaction = sigaction {
        __sigaction_handler: C2Rust_Unnamed_10 {
            sa_handler: None,
        },
        sa_mask: __sigset_t { __val: [0; 16] },
        sa_flags: 0,
        sa_restorer: None,
    };
    let mut status: ::core::ffi::c_int = 0;
    let mut pid: pid_t = 0;
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"client_signal\0".as_ptr() as *const ::core::ffi::c_char,
        strsignal(sig),
    );
    if sig == SIGCHLD {
        loop {
            pid = waitpid(WAIT_ANY, &raw mut status, WNOHANG) as pid_t;
            if pid == 0 as ::core::ffi::c_int {
                break;
            }
            if pid != -1 as ::core::ffi::c_int {
                continue;
            }
            if *__errno_location() == ECHILD {
                break;
            }
            log_debug(
                b"waitpid failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
                strerror(*__errno_location()),
            );
        }
    } else if client_attached == 0 {
        if sig == SIGTERM || sig == SIGHUP {
            proc_exit(client_proc);
        }
    } else {
        match sig {
            SIGHUP => {
                client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_LOST_TTY;
                client_exitval = 1 as ::core::ffi::c_int;
                proc_send(
                    client_peer,
                    msgtype::MSG_EXITING,
                    -1 as ::core::ffi::c_int,
                    ::core::ptr::null::<::core::ffi::c_void>(),
                    0 as size_t,
                );
            }
            SIGTERM => {
                if client_suspended == 0 {
                    client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_TERMINATED;
                }
                client_exitval = 1 as ::core::ffi::c_int;
                proc_send(
                    client_peer,
                    msgtype::MSG_EXITING,
                    -1 as ::core::ffi::c_int,
                    ::core::ptr::null::<::core::ffi::c_void>(),
                    0 as size_t,
                );
            }
            SIGWINCH => {
                proc_send(
                    client_peer,
                    msgtype::MSG_RESIZE,
                    -1 as ::core::ffi::c_int,
                    ::core::ptr::null::<::core::ffi::c_void>(),
                    0 as size_t,
                );
            }
            SIGCONT => {
                memset(
                    &raw mut sigact as *mut ::core::ffi::c_void,
                    0 as ::core::ffi::c_int,
                    ::core::mem::size_of::<sigaction>(),
                );
                sigemptyset(&raw mut sigact.sa_mask);
                sigact.sa_flags = SA_RESTART;
                sigact.__sigaction_handler.sa_handler = ::core::mem::transmute::<
                    intptr_t,
                    __sighandler_t,
                >(1 as ::core::ffi::c_int as intptr_t);
                if sigaction(
                    SIGTSTP,
                    &raw mut sigact,
                    ::core::ptr::null_mut::<sigaction>(),
                ) != 0 as ::core::ffi::c_int
                {
                    fatal(b"sigaction failed\0".as_ptr() as *const ::core::ffi::c_char);
                }
                proc_send(
                    client_peer,
                    msgtype::MSG_WAKEUP,
                    -1 as ::core::ffi::c_int,
                    ::core::ptr::null::<::core::ffi::c_void>(),
                    0 as size_t,
                );
                client_suspended = 0 as ::core::ffi::c_int;
            }
            _ => {}
        }
    };
}
unsafe extern "C" fn client_file_check_cb(
    _c: *mut client,
    _path: *const ::core::ffi::c_char,
    _error: ::core::ffi::c_int,
    _closed: ::core::ffi::c_int,
    _buffer: *mut evbuffer,
    _data: *mut ::core::ffi::c_void,
) {
    if client_exitflag != 0 {
        client_exit();
    }
}
unsafe extern "C" fn client_dispatch(
    mut imsg: *mut imsg,
    _arg: *mut ::core::ffi::c_void,
) {
    if imsg.is_null() {
        if client_exitflag == 0 {
            client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_LOST_SERVER;
            client_exitval = 1 as ::core::ffi::c_int;
        }
        proc_exit(client_proc);
        return;
    }
    if client_attached != 0 {
        client_dispatch_attached(imsg);
    } else {
        client_dispatch_wait(imsg);
    };
}
unsafe extern "C" fn client_dispatch_exit_message(
    mut data: *mut ::core::ffi::c_char,
    mut datalen: size_t,
) {
    let mut retval: ::core::ffi::c_int = 0;
    if datalen < ::core::mem::size_of::<::core::ffi::c_int>() && datalen != 0 as size_t {
        fatalx(b"bad MSG_EXIT size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if datalen >= ::core::mem::size_of::<::core::ffi::c_int>() {
        memcpy(
            &raw mut retval as *mut ::core::ffi::c_void,
            data as *const ::core::ffi::c_void,
            ::core::mem::size_of::<::core::ffi::c_int>(),
        );
        client_exitval = retval;
    }
    if datalen > ::core::mem::size_of::<::core::ffi::c_int>() {
        datalen = (datalen as ::core::ffi::c_ulong)
            .wrapping_sub(
                ::core::mem::size_of::<::core::ffi::c_int>() as ::core::ffi::c_ulong,
            ) as size_t;
        data = data.offset(::core::mem::size_of::<::core::ffi::c_int>() as isize);
        client_exitmessage = xmalloc(datalen) as *mut ::core::ffi::c_char;
        memcpy(
            client_exitmessage as *mut ::core::ffi::c_void,
            data as *const ::core::ffi::c_void,
            datalen,
        );
        *client_exitmessage.offset(datalen.wrapping_sub(1 as size_t) as isize) = '\0'
            as ::core::ffi::c_char;
        client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_MESSAGE_PROVIDED;
    }
}
unsafe extern "C" fn client_dispatch_wait(mut imsg: *mut imsg) {
    let mut data: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut datalen: ssize_t = 0;
    static mut pledge_applied: ::core::ffi::c_int = 0;
    if pledge_applied == 0 {
        if 0 as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
            fatal(b"pledge failed\0".as_ptr() as *const ::core::ffi::c_char);
        }
        pledge_applied = 1 as ::core::ffi::c_int;
    }
    data = (*imsg).data as *mut ::core::ffi::c_char;
    datalen = ((*imsg).hdr.len as usize).wrapping_sub(IMSG_HEADER_SIZE) as ssize_t;
    match (*imsg).hdr.r#type {
        203 | 210 => {
            client_dispatch_exit_message(data, datalen as size_t);
            client_exitflag = 1 as ::core::ffi::c_int;
            client_exit();
        }
        207 => {
            if datalen != 0 as ssize_t {
                fatalx(b"bad MSG_READY size\0".as_ptr() as *const ::core::ffi::c_char);
            }
            client_attached = 1 as ::core::ffi::c_int;
            proc_send(
                client_peer,
                msgtype::MSG_RESIZE,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        12 => {
            if datalen != 0 as ssize_t {
                fatalx(b"bad MSG_VERSION size\0".as_ptr() as *const ::core::ffi::c_char);
            }
            fprintf(
                stderr,
                b"protocol version mismatch (client %d, server %u)\n\0".as_ptr()
                    as *const ::core::ffi::c_char,
                PROTOCOL_VERSION,
                (*imsg).hdr.peerid & 0xff as uint32_t,
            );
            client_exitval = 1 as ::core::ffi::c_int;
            proc_exit(client_proc);
        }
        218 => {
            if datalen as usize != ::core::mem::size_of::<uint64_t>() {
                fatalx(b"bad MSG_FLAGS string\0".as_ptr() as *const ::core::ffi::c_char);
            }
            memcpy(
                &raw mut client_flags as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                ::core::mem::size_of::<uint64_t>(),
            );
            log_debug(
                b"new flags are %#llx\0".as_ptr() as *const ::core::ffi::c_char,
                client_flags as ::core::ffi::c_ulonglong,
            );
        }
        209 => {
            if datalen == 0 as ssize_t
                || *data.offset(datalen - 1 as ssize_t) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
            {
                fatalx(b"bad MSG_SHELL string\0".as_ptr() as *const ::core::ffi::c_char);
            }
            client_exec(data, shell_command);
        }
        201 | 202 => {
            proc_send(
                client_peer,
                msgtype::MSG_EXITING,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        204 => {
            proc_exit(client_proc);
        }
        300 => {
            file_read_open(
                &raw mut client_files,
                client_peer,
                imsg,
                1 as ::core::ffi::c_int,
                (client_flags & CLIENT_CONTROL as uint64_t == 0) as ::core::ffi::c_int,
                Some(
                    client_file_check_cb
                        as unsafe extern "C" fn(
                            *mut client,
                            *const ::core::ffi::c_char,
                            ::core::ffi::c_int,
                            ::core::ffi::c_int,
                            *mut evbuffer,
                            *mut ::core::ffi::c_void,
                        ) -> (),
                ),
                NULL,
            );
        }
        307 => {
            file_read_cancel(&raw mut client_files, imsg);
        }
        303 => {
            file_write_open(
                &raw mut client_files,
                client_peer,
                imsg,
                1 as ::core::ffi::c_int,
                (client_flags & CLIENT_CONTROL as uint64_t == 0) as ::core::ffi::c_int,
                Some(
                    client_file_check_cb
                        as unsafe extern "C" fn(
                            *mut client,
                            *const ::core::ffi::c_char,
                            ::core::ffi::c_int,
                            ::core::ffi::c_int,
                            *mut evbuffer,
                            *mut ::core::ffi::c_void,
                        ) -> (),
                ),
                NULL,
            );
        }
        304 => {
            file_write_data(&raw mut client_files, imsg);
        }
        306 => {
            file_write_close(&raw mut client_files, imsg);
        }
        211 | 212 | 213 => {
            fprintf(
                stderr,
                b"server version is too old for client\n\0".as_ptr()
                    as *const ::core::ffi::c_char,
            );
            proc_exit(client_proc);
        }
        _ => {
            log_debug(
                b"unknown message type %u\0".as_ptr() as *const ::core::ffi::c_char,
                (*imsg).hdr.r#type,
            );
        }
    };
}
unsafe extern "C" fn client_dispatch_attached(mut imsg: *mut imsg) {
    let mut sigact: sigaction = sigaction {
        __sigaction_handler: C2Rust_Unnamed_10 {
            sa_handler: None,
        },
        sa_mask: __sigset_t { __val: [0; 16] },
        sa_flags: 0,
        sa_restorer: None,
    };
    let mut data: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut datalen: ssize_t = 0;
    data = (*imsg).data as *mut ::core::ffi::c_char;
    datalen = ((*imsg).hdr.len as usize).wrapping_sub(IMSG_HEADER_SIZE) as ssize_t;
    match (*imsg).hdr.r#type {
        218 => {
            if datalen as usize != ::core::mem::size_of::<uint64_t>() {
                fatalx(b"bad MSG_FLAGS string\0".as_ptr() as *const ::core::ffi::c_char);
            }
            memcpy(
                &raw mut client_flags as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                ::core::mem::size_of::<uint64_t>(),
            );
            log_debug(
                b"new flags are %#llx\0".as_ptr() as *const ::core::ffi::c_char,
                client_flags as ::core::ffi::c_ulonglong,
            );
        }
        201 | 202 => {
            if datalen == 0 as ssize_t
                || *data.offset(datalen - 1 as ssize_t) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
            {
                fatalx(
                    b"bad MSG_DETACH string\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            client_exitsession = xstrdup(data);
            client_exittype = msgtype((*imsg).hdr.r#type as ::core::ffi::c_uint);
            if (*imsg).hdr.r#type
                == msgtype::MSG_DETACHKILL.0 as ::core::ffi::c_int as uint32_t
            {
                client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_DETACHED_HUP;
            } else {
                client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_DETACHED;
            }
            proc_send(
                client_peer,
                msgtype::MSG_EXITING,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        217 => {
            if datalen == 0 as ssize_t
                || *data.offset(datalen - 1 as ssize_t) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
                || strlen(data).wrapping_add(1 as size_t) == datalen as size_t
            {
                fatalx(b"bad MSG_EXEC string\0".as_ptr() as *const ::core::ffi::c_char);
            }
            client_execcmd = xstrdup(data);
            client_execshell = xstrdup(
                data
                    .offset(strlen(data) as isize)
                    .offset(1 as ::core::ffi::c_int as isize),
            );
            client_exittype = msgtype((*imsg).hdr.r#type as ::core::ffi::c_uint);
            proc_send(
                client_peer,
                msgtype::MSG_EXITING,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        203 => {
            client_dispatch_exit_message(data, datalen as size_t);
            if client_exitreason.0 == C2Rust_Unnamed_50::CLIENT_EXIT_NONE.0 {
                client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_EXITED;
            }
            proc_send(
                client_peer,
                msgtype::MSG_EXITING,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        204 => {
            if datalen != 0 as ssize_t {
                fatalx(b"bad MSG_EXITED size\0".as_ptr() as *const ::core::ffi::c_char);
            }
            proc_exit(client_proc);
        }
        210 => {
            if datalen != 0 as ssize_t {
                fatalx(
                    b"bad MSG_SHUTDOWN size\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            proc_send(
                client_peer,
                msgtype::MSG_EXITING,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
            client_exitreason = C2Rust_Unnamed_50::CLIENT_EXIT_SERVER_EXITED;
            client_exitval = 1 as ::core::ffi::c_int;
        }
        214 => {
            if datalen != 0 as ssize_t {
                fatalx(b"bad MSG_SUSPEND size\0".as_ptr() as *const ::core::ffi::c_char);
            }
            memset(
                &raw mut sigact as *mut ::core::ffi::c_void,
                0 as ::core::ffi::c_int,
                ::core::mem::size_of::<sigaction>(),
            );
            sigemptyset(&raw mut sigact.sa_mask);
            sigact.sa_flags = SA_RESTART;
            sigact.__sigaction_handler.sa_handler = SIG_DFL;
            if sigaction(SIGTSTP, &raw mut sigact, ::core::ptr::null_mut::<sigaction>())
                != 0 as ::core::ffi::c_int
            {
                fatal(b"sigaction failed\0".as_ptr() as *const ::core::ffi::c_char);
            }
            client_suspended = 1 as ::core::ffi::c_int;
            kill(getpid(), SIGTSTP);
        }
        206 => {
            if datalen == 0 as ssize_t
                || *data.offset(datalen - 1 as ssize_t) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
            {
                fatalx(b"bad MSG_LOCK string\0".as_ptr() as *const ::core::ffi::c_char);
            }
            system(data);
            proc_send(
                client_peer,
                msgtype::MSG_UNLOCK,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        _ => {
            log_debug(
                b"unknown message type %u\0".as_ptr() as *const ::core::ffi::c_char,
                (*imsg).hdr.r#type,
            );
        }
    };
}
