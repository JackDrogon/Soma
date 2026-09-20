use crate::app::server_client::server_client_create;
pub use crate::app::server_client::{CLIENT_DEAD, client, key_event, mouse_event};
use crate::app::server_client::{
    server_client_create_connection, server_client_dispatch_tty, server_client_loop,
    server_client_lost,
};
pub use crate::command::arguments::args;
pub use crate::command::cmd::cmds;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::cmdq_next;
pub use crate::config::options::options;
pub use crate::format::format_tree;
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink};
pub use crate::process::proc::tmuxpeer;
pub use crate::terminal::input::input_request;
pub use crate::terminal::screen::screen;
pub use crate::terminal::tty::tty;
pub use crate::terminal::tty_term::tty_code;
use std::os::fd::FromRawFd;
use std::os::unix::net::UnixListener as StdUnixListener;
use tokio::net::UnixListener;
use tokio::sync::watch;

pub use crate::config::options::options_entry;

use crate::app::driver::{RoleDriver, run_role};
use crate::app::endpoint::endpoint_dispatch;
use crate::app::file::file_fire_pending_done;
use crate::command::cmd_run_shell::cmd_run_shell_dispatch;
use crate::control::control_dispatch;
use crate::format::format_job_dispatch;
use crate::ipc::transport::run_listener;
use crate::process::job::{job_check_died, job_dispatch, job_kill_all, job_still_running};
pub use crate::process::proc::tmuxproc;
use crate::process::proc::{
    proc_clear_signals, proc_fork_and_daemon, proc_loop, proc_prepare_signals,
    proc_set_original_signal_mask, proc_shutdown, proc_start, proc_toggle_log,
};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{
    IoTaskKind, ModelLink, QuiesceIntent, ResourceLifecycle, TaskMetadata, UnregisteredResource,
};

unsafe extern "C" {
    #[link_name = "soma_event_add"]
    unsafe fn event_add(ev: *mut event, timeout: *const timeval) -> ::core::ffi::c_int;
    #[link_name = "soma_event_del"]
    unsafe fn event_del(_: *mut event) -> ::core::ffi::c_int;
    #[link_name = "soma_event_initialized"]
    unsafe fn event_initialized(ev: *const event) -> ::core::ffi::c_int;
    #[link_name = "soma_event_set"]
    unsafe fn event_set(
        _: *mut event,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_short,
        _: Option<
            unsafe extern "C" fn(
                ::core::ffi::c_int,
                ::core::ffi::c_short,
                *mut ::core::ffi::c_void,
            ) -> (),
        >,
        _: *mut ::core::ffi::c_void,
    );
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn xvasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::VaList,
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    static mut start_time: timeval;
    static mut socket_path: *const ::core::ffi::c_char;
    unsafe fn setblocking(_: ::core::ffi::c_int, _: ::core::ffi::c_int);
    unsafe fn get_timer() -> uint64_t;
    unsafe fn format_tidy_jobs();
    unsafe fn hooks_build_events();
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn options_set_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_longlong,
    ) -> *mut options_entry;
    unsafe fn tty_create_log();
    unsafe fn cmd_find_clear_state(_: *mut cmd_find_state, _: ::core::ffi::c_int);
    unsafe fn cmd_find_valid_state(_: *mut cmd_find_state) -> ::core::ffi::c_int;
    unsafe fn cmd_wait_for_flush();
    unsafe fn key_bindings_init();
    unsafe fn server_destroy_pane(_: *mut window_pane, _: ::core::ffi::c_int);
    unsafe fn prompt_save_history();
    unsafe fn input_key_build();
    static mut windows: windows;
    static mut all_window_panes: window_pane_tree;
    unsafe fn windows_RB_MINMAX(_: *mut windows, _: ::core::ffi::c_int) -> *mut window;
    unsafe fn windows_RB_NEXT(_: *mut window) -> *mut window;
    unsafe fn window_pane_wait_finish(_: *mut window_pane);
    unsafe fn window_pane_destroy_ready(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn control_build_events();
    static mut sessions: sessions;
    unsafe fn sessions_empty() -> ::core::ffi::c_int;
    unsafe fn sessions_clear();
    unsafe fn windows_clear();
    unsafe fn all_window_panes_clear();
    unsafe fn sessions_RB_NEXT(_: *mut session) -> *mut session;
    unsafe fn sessions_RB_MINMAX(_: *mut sessions, _: ::core::ffi::c_int) -> *mut session;
    unsafe fn session_destroy(
        _: *mut session,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
    );
    unsafe fn utf8_update_width_cache();
    unsafe fn log_get_level() -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn spawn_editor_finish(_: *mut window_pane);
    unsafe fn server_acl_init();
    unsafe fn server_acl_join(_: *mut client) -> ::core::ffi::c_int;
}
pub use crate::platform::libc_bindings::{
    __CONST_SOCKADDR_ARG, __mode_t, __socket_type, __time_t, AF_UNIX, ECHILD, EINVAL, ENAMETOOLONG,
    S_IRGRP, S_IROTH, S_IRUSR, S_IRWXG, S_IRWXO, S_IXGRP, S_IXOTH, S_IXUSR, SIGCHLD, SIGCONT,
    SIGINT, SIGTERM, SIGTTIN, SIGTTOU, SIGUSR1, SIGUSR2, WAIT_ANY, WNOHANG, WUNTRACED, mode_t,
    pid_t, sa_family_t, size_t, sockaddr, sockaddr_un, socklen_t, stat, time_t, timespec, timeval,
    u_char, u_int, u_short, uint64_t,
};
use crate::platform::libc_bindings::{
    __errno_location, bind, chmod, close, exit, fprintf, free, gettimeofday, kill, killpg,
    libc_stat as stat, listen, malloc_trim, memset, socket, stderr, strerror, strlcpy, strsignal,
    time, umask, unlink, waitpid,
};
pub use crate::runtime::{bufferevent, evbuffer, event};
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
pub struct client_files {
    pub rbh_root: *mut client_file,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct client_file {
    pub c: *mut client,
    pub peer: *mut tmuxpeer,
    pub tree: *mut client_files,
    pub references: ::core::ffi::c_int,
    pub stream: ::core::ffi::c_int,
    pub path: *mut ::core::ffi::c_char,
    pub buffer: *mut evbuffer,
    pub event: *mut bufferevent,
    pub fd: ::core::ffi::c_int,
    pub error: ::core::ffi::c_int,
    pub closed: ::core::ffi::c_int,
    pub cb: client_file_cb,
    pub data: *mut ::core::ffi::c_void,
    pub entry: C2Rust_Unnamed_12,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_12 {
    pub rbe_left: *mut client_file,
    pub rbe_right: *mut client_file,
    pub rbe_parent: *mut client_file,
    pub rbe_color: ::core::ffi::c_int,
}
pub type client_file_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *const ::core::ffi::c_char,
        ::core::ffi::c_int,
        ::core::ffi::c_int,
        *mut evbuffer,
        *mut ::core::ffi::c_void,
    ) -> (),
>;
pub type overlay_resize_cb =
    Option<unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> ()>;
pub type overlay_free_cb =
    Option<unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> ()>;
pub type overlay_key_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *mut ::core::ffi::c_void,
        *mut key_event,
    ) -> ::core::ffi::c_int,
>;
pub type key_code = ::core::ffi::c_ulonglong;
pub type overlay_draw_cb =
    Option<unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> ()>;
pub type overlay_mode_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *mut ::core::ffi::c_void,
        *mut u_int,
        *mut u_int,
    ) -> *mut screen,
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct progress_bar {
    pub state: progress_bar_state,
    pub progress: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct progress_bar_state(pub ::core::ffi::c_uint);
impl progress_bar_state {
    pub const PROGRESS_BAR_HIDDEN: Self = Self(0);
    pub const PROGRESS_BAR_NORMAL: Self = Self(1);
    pub const PROGRESS_BAR_ERROR: Self = Self(2);
    pub const PROGRESS_BAR_INDETERMINATE: Self = Self(3);
    pub const PROGRESS_BAR_PAUSED: Self = Self(4);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct grid_cell {
    pub data: utf8_data,
    pub attr: u_short,
    pub flags: u_char,
    pub fg: ::core::ffi::c_int,
    pub bg: ::core::ffi::c_int,
    pub us: ::core::ffi::c_int,
    pub link: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct utf8_data {
    pub data: [u_char; 32],
    pub have: u_char,
    pub size: u_char,
    pub width: u_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct grid {
    pub flags: ::core::ffi::c_int,
    pub sx: u_int,
    pub sy: u_int,
    pub hscrolled: u_int,
    pub hsize: u_int,
    pub hlimit: u_int,
    pub scroll_added: u_int,
    pub scroll_collected: u_int,
    pub scroll_generation: u_int,
    pub linedata: *mut grid_line,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct grid_line {
    pub celldata: *mut grid_cell_entry,
    pub extddata: *mut grid_extd_entry,
    pub cellused: u_short,
    pub cellsize: u_short,
    pub extdsize: u_int,
    pub time: u_int,
    pub osc133_data: osc133_data,
    pub flags: u_short,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct osc133_data {
    pub prompt_col: u_short,
    pub cmd_col: u_short,
    pub out_start_col: u_short,
    pub out_end_col: u_short,
    pub exit_status: u_char,
}
#[derive(Copy, Clone)]
#[repr(C, packed)]
pub struct grid_extd_entry {
    pub data: utf8_char,
    pub attr: u_short,
    pub flags: u_char,
    pub fg: ::core::ffi::c_int,
    pub bg: ::core::ffi::c_int,
    pub us: ::core::ffi::c_int,
    pub link: u_int,
}
pub type utf8_char = u_int;
#[derive(Copy, Clone)]
#[repr(C, packed)]
pub struct grid_cell_entry {
    pub c2rust_unnamed: C2Rust_Unnamed_13,
    pub flags: u_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_13 {
    pub offset: u_int,
    pub data: C2Rust_Unnamed_14,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_14 {
    pub attr: u_char,
    pub fg: u_char,
    pub bg: u_char,
    pub data: u_char,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct screen_cursor_style(pub ::core::ffi::c_uint);
impl screen_cursor_style {
    pub const SCREEN_CURSOR_DEFAULT: Self = Self(0);
    pub const SCREEN_CURSOR_BLOCK: Self = Self(1);
    pub const SCREEN_CURSOR_UNDERLINE: Self = Self(2);
    pub const SCREEN_CURSOR_BAR: Self = Self(3);
}
pub type overlay_check_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *mut ::core::ffi::c_void,
        u_int,
        u_int,
        u_int,
    ) -> *mut visible_ranges,
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct visible_ranges {
    pub ranges: *mut visible_range,
    pub used: u_int,
    pub size: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct visible_range {
    pub px: u_int,
    pub nx: u_int,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct layout_cell {
    pub r#type: layout_type,
    pub flags: ::core::ffi::c_int,
    pub parent: *mut layout_cell,
    pub g: layout_geometry,
    pub fg: layout_geometry,
    pub wp: *mut window_pane,
    pub cells: layout_cells,
    pub entry: C2Rust_Unnamed_23,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_23 {
    pub tqe_next: *mut layout_cell,
    pub tqe_prev: *mut *mut layout_cell,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct layout_cells {
    pub tqh_first: *mut layout_cell,
    pub tqh_last: *mut *mut layout_cell,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct style {
    pub gc: grid_cell,
    pub ignore: ::core::ffi::c_int,
    pub dim: ::core::ffi::c_int,
    pub fill: ::core::ffi::c_int,
    pub align: style_align,
    pub list: style_list,
    pub range_type: style_range_type,
    pub range_argument: u_int,
    pub range_string: [::core::ffi::c_char; 16],
    pub width: ::core::ffi::c_int,
    pub width_percentage: ::core::ffi::c_int,
    pub pad: ::core::ffi::c_int,
    pub default_type: style_default_type,
    pub link: u_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_default_type(pub ::core::ffi::c_uint);
impl style_default_type {
    pub const STYLE_DEFAULT_BASE: Self = Self(0);
    pub const STYLE_DEFAULT_PUSH: Self = Self(1);
    pub const STYLE_DEFAULT_POP: Self = Self(2);
    pub const STYLE_DEFAULT_SET: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_range_type(pub ::core::ffi::c_uint);
impl style_range_type {
    pub const STYLE_RANGE_NONE: Self = Self(0);
    pub const STYLE_RANGE_LEFT: Self = Self(1);
    pub const STYLE_RANGE_RIGHT: Self = Self(2);
    pub const STYLE_RANGE_PANE: Self = Self(3);
    pub const STYLE_RANGE_WINDOW: Self = Self(4);
    pub const STYLE_RANGE_SESSION: Self = Self(5);
    pub const STYLE_RANGE_USER: Self = Self(6);
    pub const STYLE_RANGE_CONTROL: Self = Self(7);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_list(pub ::core::ffi::c_uint);
impl style_list {
    pub const STYLE_LIST_OFF: Self = Self(0);
    pub const STYLE_LIST_ON: Self = Self(1);
    pub const STYLE_LIST_FOCUS: Self = Self(2);
    pub const STYLE_LIST_LEFT_MARKER: Self = Self(3);
    pub const STYLE_LIST_RIGHT_MARKER: Self = Self(4);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct style_align(pub ::core::ffi::c_uint);
impl style_align {
    pub const STYLE_ALIGN_DEFAULT: Self = Self(0);
    pub const STYLE_ALIGN_LEFT: Self = Self(1);
    pub const STYLE_ALIGN_CENTRE: Self = Self(2);
    pub const STYLE_ALIGN_RIGHT: Self = Self(3);
    pub const STYLE_ALIGN_ABSOLUTE_CENTRE: Self = Self(4);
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
    pub entry: C2Rust_Unnamed_29,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_29 {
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
    pub key_table:
        Option<unsafe extern "C" fn(*mut window_mode_entry) -> *const ::core::ffi::c_char>,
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
    pub formats: Option<unsafe extern "C" fn(*mut window_mode_entry, *mut format_tree) -> ()>,
    pub get_screen: Option<unsafe extern "C" fn(*mut window_mode_entry) -> *mut screen>,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane_offset {
    pub used: size_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_line_entry {
    pub expanded: *mut ::core::ffi::c_char,
    pub ranges: style_ranges,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_ranges {
    pub tqh_first: *mut style_range,
    pub tqh_last: *mut *mut style_range,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct style_range {
    pub r#type: style_range_type,
    pub argument: u_int,
    pub string: [::core::ffi::c_char; 16],
    pub start: u_int,
    pub end: u_int,
    pub entry: C2Rust_Unnamed_30,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_30 {
    pub tqe_next: *mut style_range,
    pub tqe_prev: *mut *mut style_range,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct client_theme(pub ::core::ffi::c_uint);
impl client_theme {
    pub const THEME_UNKNOWN: Self = Self(0);
    pub const THEME_LIGHT: Self = Self(1);
    pub const THEME_DARK: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct colour_palette {
    pub fg: ::core::ffi::c_int,
    pub bg: ::core::ffi::c_int,
    pub palette: *mut ::core::ffi::c_int,
    pub default_palette: *mut ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane_resizes {
    pub tqh_first: *mut window_pane_resize,
    pub tqh_last: *mut *mut window_pane_resize,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane_resize {
    pub sx: u_int,
    pub sy: u_int,
    pub osx: u_int,
    pub osy: u_int,
    pub entry: C2Rust_Unnamed_31,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_31 {
    pub tqe_next: *mut window_pane_resize,
    pub tqe_prev: *mut *mut window_pane_resize,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct layout_geometry {
    pub sx: u_int,
    pub sy: u_int,
    pub xoff: ::core::ffi::c_int,
    pub yoff: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct layout_type(pub ::core::ffi::c_uint);
impl layout_type {
    pub const LAYOUT_LEFTRIGHT: Self = Self(0);
    pub const LAYOUT_TOPBOTTOM: Self = Self(1);
    pub const LAYOUT_WINDOWPANE: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_panes {
    pub tqh_first: *mut window_pane,
    pub tqh_last: *mut *mut window_pane,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct key_table {
    pub name: *const ::core::ffi::c_char,
    pub activity_time: timeval,
    pub key_bindings: key_bindings,
    pub default_key_bindings: key_bindings,
    pub references: u_int,
    pub entry: C2Rust_Unnamed_32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_32 {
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
    pub entry: C2Rust_Unnamed_33,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_33 {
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
pub struct C2Rust_Unnamed_34(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_34 {
    pub const CLIENT_EXIT_RETURN: Self = Self(0);
    pub const CLIENT_EXIT_SHUTDOWN: Self = Self(1);
    pub const CLIENT_EXIT_DETACH: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_requests {
    pub tqh_first: *mut input_request,
    pub tqh_last: *mut *mut input_request,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct status_line {
    pub timer: event,
    pub screen: screen,
    pub active: *mut screen,
    pub references: ::core::ffi::c_int,
    pub prompt_cx: u_int,
    pub style: grid_cell,
    pub entries: [style_line_entry; 5],
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_term {
    pub name: *mut ::core::ffi::c_char,
    pub tty: *mut tty,
    pub applied_features: ::core::ffi::c_int,
    pub acs: [[::core::ffi::c_char; 2]; 256],
    pub codes: *mut tty_code,
    pub flags: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub le_next: *mut tty_term,
    pub le_prev: *mut *mut tty_term,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane_tree {
    pub rbh_root: *mut window_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct windows {
    pub rbh_root: *mut window,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct sessions {
    pub rbh_root: *mut session,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct message_entry {
    pub msg: *mut ::core::ffi::c_char,
    pub msg_num: u_int,
    pub msg_time: timeval,
    pub entry: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub tqe_next: *mut message_entry,
    pub tqe_prev: *mut *mut message_entry,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct message_list {
    pub tqh_first: *mut message_entry,
    pub tqh_last: *mut *mut message_entry,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct clients {
    pub tqh_first: *mut client,
    pub tqh_last: *mut *mut client,
}
pub use crate::platform::libc_bindings::ACCESSPERMS;
pub use crate::platform::libc_bindings::NULL;
pub const EV_TIMEOUT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const EV_READ: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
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
static mut server_ev_tidy: event = event::ZERO;
#[unsafe(no_mangle)]
pub static mut marked_pane: cmd_find_state = cmd_find_state {
    flags: 0,
    current: ::core::ptr::null_mut::<cmd_find_state>(),
    s: ::core::ptr::null_mut::<session>(),
    wl: ::core::ptr::null_mut::<winlink>(),
    w: ::core::ptr::null_mut::<window>(),
    wp: ::core::ptr::null_mut::<window_pane>(),
    idx: 0,
};
static mut message_next: u_int = 0;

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
            .unwrap_or_else(|_| fatal(b"set listener nonblocking\0".as_ptr().cast()));
        let listener = UnixListener::from_std(listener)
            .unwrap_or_else(|_| fatal(b"register server listener\0".as_ptr().cast()));
        let (resource, source, lease, accepted, data) = {
            let mut io = driver.io_context();
            let resource = io
                .resources_mut()
                .try_register(UnregisteredResource::Listener(listener), ModelLink::Role)
                .unwrap_or_else(|_| fatal(b"register listener root\0".as_ptr().cast()));
            let source = io
                .resources()
                .source(resource)
                .expect("listener has no epoch");
            let lease = io
                .resources()
                .try_lease_transport(resource)
                .unwrap_or_else(|_| fatal(b"lease listener root\0".as_ptr().cast()));
            (
                resource,
                source,
                lease,
                io.accepted_input(),
                io.data_entry(),
            )
        };
        let (cancel, cancel_receiver) = watch::channel(false);
        driver
            .try_spawn_io_task(
                TaskMetadata::new(source, IoTaskKind::ListenerAccept),
                run_listener(
                    source,
                    lease,
                    accepted,
                    cancel_receiver,
                    ResourceFlowProducer::new(source, data),
                ),
            )
            .unwrap_or_else(|_| fatal(b"spawn listener task\0".as_ptr().cast()));
        if let Some((old_resource, _, old_cancel)) = self.active.replace((resource, source, cancel))
        {
            old_cancel.send_replace(true);
            let mut io = driver.io_context();
            let _ = io
                .resources_mut()
                .begin_quiesce(old_resource, QuiesceIntent::Close);
            self.retired.push(old_resource);
        }
        server_fd = 0;
    }

    unsafe fn drive(&mut self, driver: &mut RoleDriver) {
        if let Some((resource, _, _)) = self.active.as_ref()
            && matches!(
                driver.io_context().resources().lifecycle(*resource),
                Ok(ResourceLifecycle::Faulted(_))
            )
        {
            fatal(b"server listener task failed\0".as_ptr().cast());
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
        let active_source = self.active.as_ref().map(|(_, source, _)| *source);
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
                (*c).exit_message =
                    xstrdup(b"access not allowed\0".as_ptr() as *const core::ffi::c_char);
                (*c).retval = 1;
                (*c).flags |= CLIENT_EXIT as uint64_t;
            }
            accepted_count += 1;
        }
        self.retired.retain(|resource| {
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
        if let Some((resource, _, cancel)) = self.active.take() {
            cancel.send_replace(true);
            let _ = driver
                .io_context()
                .resources_mut()
                .begin_quiesce(resource, QuiesceIntent::Close);
            self.retired.push(resource);
        }
    }
}
#[unsafe(no_mangle)]
pub static mut message_log: message_list = message_list {
    tqh_first: ::core::ptr::null_mut::<message_entry>(),
    tqh_last: ::core::ptr::null_mut::<*mut message_entry>(),
};
#[unsafe(no_mangle)]
pub static mut current_time: time_t = 0;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_set_marked(
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
) {
    cmd_find_clear_state(&raw mut marked_pane, 0 as ::core::ffi::c_int);
    marked_pane.s = s;
    marked_pane.wl = wl;
    if !wl.is_null() {
        marked_pane.w = (*wl).window;
    }
    marked_pane.wp = wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_clear_marked() {
    cmd_find_clear_state(&raw mut marked_pane, 0 as ::core::ffi::c_int);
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
        fd = socket(
            AF_UNIX,
            __socket_type::SOCK_STREAM.0 as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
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
unsafe extern "C" fn server_tidy_event(
    _fd: ::core::ffi::c_int,
    _events: ::core::ffi::c_short,
    _data: *mut ::core::ffi::c_void,
) {
    let mut tv: timeval = timeval {
        tv_sec: 3600 as __time_t,
        tv_usec: 0,
    };
    let mut t: uint64_t = get_timer();
    format_tidy_jobs();
    malloc_trim(0 as size_t);
    log_debug(
        b"%s: took %llu milliseconds\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_tidy_event\0".as_ptr() as *const ::core::ffi::c_char,
        get_timer().wrapping_sub(t) as ::core::ffi::c_ulonglong,
    );
    event_add(&raw mut server_ev_tidy, &raw mut tv);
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
        *__errno_location() = error.raw_os_error().unwrap_or(EINVAL);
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
            *__errno_location() = error.raw_os_error().unwrap_or(EINVAL);
            fatal(b"starting Tokio server backend failed\0".as_ptr() as *const ::core::ffi::c_char);
        }
    };
    server_client_flags = flags;
    server_proc = proc_start(b"server\0".as_ptr() as *const ::core::ffi::c_char);
    proc_set_original_signal_mask(
        server_proc as *mut crate::process::proc::tmuxproc,
        crate::runtime::bootstrap::original_mask()
            .expect("Tokio server created outside bootstrap signal guard"),
    );
    proc_prepare_signals(
        server_proc as *mut crate::process::proc::tmuxproc,
        Some(server_signal),
    );
    server_signal(SIGCHLD, &mut driver.io_context());
    if let Err(error) = crate::runtime::bootstrap::restore_signals() {
        *__errno_location() = error.raw_os_error().unwrap_or(EINVAL);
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
    message_log.tqh_first = ::core::ptr::null_mut::<message_entry>();
    message_log.tqh_last = &raw mut message_log.tqh_first;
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
            fprintf(
                stderr,
                b"%s\n\0".as_ptr() as *const ::core::ffi::c_char,
                cause,
            );
            exit(1 as ::core::ffi::c_int);
        }
    }

    let mut tv = timeval {
        tv_sec: 3600 as __time_t,
        tv_usec: 0,
    };
    event_set(
        &raw mut server_ev_tidy,
        -1 as ::core::ffi::c_int,
        0 as ::core::ffi::c_short,
        Some(
            server_tidy_event
                as unsafe extern "C" fn(
                    ::core::ffi::c_int,
                    ::core::ffi::c_short,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        ::core::ptr::null_mut::<::core::ffi::c_void>(),
    );
    event_add(&raw mut server_ev_tidy, &raw mut tv);
    server_acl_init();
    if let Err(error) = proc_loop(server_proc, &mut driver, |driver| {
        listener.drive(driver);
        server_loop(driver)
    })
    .await
    {
        *__errno_location() = error.raw_os_error().unwrap_or(EINVAL);
        fatal(b"Tokio server role loop failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    listener.cancel(&mut driver);
    if let Err(error) = proc_shutdown(server_proc, &mut driver).await {
        *__errno_location() = error.raw_os_error().unwrap_or(EINVAL);
        fatal(b"flushing Tokio server role failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    job_kill_all(&mut driver.io_context());
    prompt_save_history();
    if let Err(error) = driver.shutdown().await {
        *__errno_location() = error.raw_os_error().unwrap_or(EINVAL);
        fatal(b"joining Tokio server tasks failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    crate::process::proc::proc_free(server_proc);
    server_proc = core::ptr::null_mut();
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__stop!(|| ());
    crate::runtime::backend::shutdown();
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::runtime__stopped!(|| ());
}
unsafe fn server_loop(driver: &mut RoleDriver) -> ::core::ffi::c_int {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut items: u_int = 0;
    current_time = time(::core::ptr::null_mut::<time_t>());
    server_client_dispatch_tty(driver);
    job_dispatch(driver);
    endpoint_dispatch(driver);
    crate::mux::window::window_pane_lifecycle_dispatch(&mut driver.io_context());
    cmd_run_shell_dispatch(driver);
    format_job_dispatch(driver);
    file_fire_pending_done();
    loop {
        items = cmdq_next(::core::ptr::null_mut::<client>(), &mut driver.io_context());
        c = clients.tqh_first;
        while !c.is_null() {
            if (*c).flags & CLIENT_IDENTIFIED as uint64_t != 0
                && (*c).flags & CLIENT_DEAD as uint64_t == 0
            {
                items = items.wrapping_add(cmdq_next(c, &mut driver.io_context()));
            }
            c = (*c).entry.tqe_next;
        }
        if items == 0 as u_int {
            break;
        }
    }
    server_client_loop(driver);
    crate::mux::window::window_pane_lifecycle_dispatch(&mut driver.io_context());
    crate::control::control_lifecycle_dispatch(&mut driver.io_context());
    control_dispatch();
    // Commands and lifecycle completions may enqueue file callbacks after the
    // initial drain; their cmdq continuations need another core turn.
    if file_fire_pending_done() {
        driver.io_context().request_core_turn();
    }
    if options_get_number(
        global_options,
        b"exit-empty\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0
        && server_exit == 0
    {
        return 0 as ::core::ffi::c_int;
    }
    if options_get_number(
        global_options,
        b"exit-unattached\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0
    {
        if sessions_empty() == 0 {
            return 0 as ::core::ffi::c_int;
        }
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null() {
            return 0 as ::core::ffi::c_int;
        }
        c = (*c).entry.tqe_next;
    }
    cmd_wait_for_flush();
    if !clients.tqh_first.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if job_still_running(&driver.io_context()) != 0 {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn server_send_exit() {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut c1: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut s1: *mut session = ::core::ptr::null_mut::<session>();
    cmd_wait_for_flush();
    c = clients.tqh_first;
    while !c.is_null() && {
        c1 = (*c).entry.tqe_next;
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
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() && {
        s1 = sessions_RB_NEXT(s);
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
    s = sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    while !s.is_null() {
        if (*s).attached != 0 as u_int {
            n += 1;
            break;
        } else {
            s = sessions_RB_NEXT(s);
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
            || ((status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int)
                as ::core::ffi::c_schar as ::core::ffi::c_int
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
    w = windows_RB_MINMAX(&raw mut windows, RB_NEGINF);
    while !w.is_null() && {
        w1 = windows_RB_NEXT(w);
        1 as ::core::ffi::c_int != 0
    } {
        wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            if (*wp).pid == pid {
                (*wp).status = status;
                (*wp).flags |= PANE_STATUSREADY;
                log_debug(
                    b"%%%u exited\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id.get(),
                );
                (*wp).flags |= PANE_EXITED;
                window_pane_wait_finish(wp);
                spawn_editor_finish(wp);
                if window_pane_destroy_ready(wp) != 0 {
                    server_destroy_pane(wp, 1 as ::core::ffi::c_int);
                }
                break;
            } else {
                wp = (*wp).entry.tqe_next;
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
    w = windows_RB_MINMAX(&raw mut windows, RB_NEGINF);
    while !w.is_null() {
        wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            if (*wp).pid == pid {
                if killpg(pid, SIGCONT) != 0 as ::core::ffi::c_int {
                    kill(pid, SIGCONT);
                }
            }
            wp = (*wp).entry.tqe_next;
        }
        w = windows_RB_NEXT(w);
    }
    job_check_died(io, pid, status);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_add_message(
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut msg: *mut message_entry = ::core::ptr::null_mut::<message_entry>();
    let mut msg1: *mut message_entry = ::core::ptr::null_mut::<message_entry>();
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ap: ::core::ffi::VaList;
    let mut limit: u_int = 0;
    ap = c2rust_args.clone();
    xvasprintf(&raw mut s, fmt, ap.clone());
    log_debug(b"message: %s\0".as_ptr() as *const ::core::ffi::c_char, s);
    msg = xcalloc(1 as size_t, ::core::mem::size_of::<message_entry>()) as *mut message_entry;
    gettimeofday(&raw mut (*msg).msg_time, NULL);
    let c2rust_fresh0 = message_next;
    message_next = message_next.wrapping_add(1);
    (*msg).msg_num = c2rust_fresh0;
    (*msg).msg = s;
    (*msg).entry.tqe_next = ::core::ptr::null_mut::<message_entry>();
    (*msg).entry.tqe_prev = message_log.tqh_last;
    *message_log.tqh_last = msg;
    message_log.tqh_last = &raw mut (*msg).entry.tqe_next;
    limit = options_get_number(
        global_options,
        b"message-limit\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    msg = message_log.tqh_first;
    while !msg.is_null() && {
        msg1 = (*msg).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if (*msg).msg_num.wrapping_add(limit) >= message_next {
            break;
        }
        free((*msg).msg as *mut ::core::ffi::c_void);
        if !(*msg).entry.tqe_next.is_null() {
            (*(*msg).entry.tqe_next).entry.tqe_prev = (*msg).entry.tqe_prev;
        } else {
            message_log.tqh_last = (*msg).entry.tqe_prev;
        }
        *(*msg).entry.tqe_prev = (*msg).entry.tqe_next;
        free(msg as *mut ::core::ffi::c_void);
        msg = msg1;
    }
}
