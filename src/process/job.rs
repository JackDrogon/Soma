pub use crate::app::server_client::{client, key_event, mouse_event};
use std::ffi::{CStr, CString};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream as StdUnixStream;

use tokio::net::UnixStream;
use tokio::sync::{mpsc, watch};

use crate::app::driver::{
    ContinuationFailure, ContinuationOutcome, ContinuationRegistrationError, IoContext,
    PendingContinuationId,
};
use crate::app::tmux::{HomeCandidate, find_home_candidate, shell_argv0};
pub use crate::command::cmd_find::cmd_find_state;
use crate::environment::{environ, environ_copy, environ_free};
use crate::platform::libc_bindings::{
    close, fork, free, ioctl, kill, killpg, memset, sigfillset, sigprocmask, socketpair, strlcpy,
};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::job_driver::{
    JobControl, JobDriverEvent, JobOutputSender, JobTerminalCause, JobTransport, job_output_channel,
};
use crate::process::{
    ChildArgv, ChildCString, ChildEnvp, ExecSignalState, JobEnvironment, JobEnvironmentCandidates,
    JobSpawnData, PreparedArgv, PreparedCString, PreparedEnvironment, PreparedEnvironmentVariant,
    PwdMode, job_child_exec,
};
use crate::runtime::flow::ResourceFlowProducer;
use crate::runtime::identity::{JobId, ResourceId};
use crate::runtime::io::{
    HandoffEndpoint, IoTaskKind, ModelLink, PollableTaskResource, QuiesceIntent, QuiesceOutcome,
    ResourceOperationError, TaskMetadata, TransportTaskResource, UnregisteredResource,
};
pub use crate::terminal::screen::screen;
pub use crate::terminal::tty::tty;

pub use crate::command::arguments::args;
pub use crate::command::cmd::cmds;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
pub use crate::format::format_tree;
pub use crate::mux::session::session;
pub use crate::mux::window::{window_pane, winlink};
pub use crate::process::proc::tmuxpeer;
pub use crate::terminal::input::input_request;
pub use crate::terminal::tty_term::tty_code;

unsafe extern "C" {
    unsafe fn fdforkpty(
        _: ::core::ffi::c_int,
        _: *mut ::core::ffi::c_int,
        _: *mut ::core::ffi::c_char,
        _: *mut termios,
        _: *mut winsize,
    ) -> pid_t;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    static mut global_s_options: *mut options;
    static mut ptm_fd: ::core::ffi::c_int;
    unsafe fn checkshell(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn setblocking(_: ::core::ffi::c_int, _: ::core::ffi::c_int);
    static mut cfg_finished: ::core::ffi::c_int;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn environ_for_session(_: *mut session, _: ::core::ffi::c_int) -> *mut environ;
    unsafe fn cmd_log_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn cmd_stringify_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn cmdq_print(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::platform::libc_bindings::{
    __socket_type, pid_t, sigset_t, size_t, termios, timeval, u_char, u_int, u_short, winsize,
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
pub struct job {
    pub(crate) id: JobId,
    pub state: C2Rust_Unnamed_37,
    pub flags: ::core::ffi::c_int,
    command: CString,
    pub pid: pid_t,
    pub tty: [::core::ffi::c_char; 32],
    pub status: ::core::ffi::c_int,
    pub updatecb: job_update_cb,
    pub completecb: job_complete_cb,
    pub freecb: job_free_cb,
    pub data: *mut ::core::ffi::c_void,
    resource: ResourceId,
    source: crate::runtime::flow::ResourceEpoch,
    output: JobOutputSender,
    control: watch::Sender<JobControl>,
    input: Vec<u8>,
    terminal: Option<JobTerminalCause>,
    child_reaped: bool,
    release: Option<JobRelease>,
    pending_resize: Option<(u_int, u_int)>,
}
/// Opaque reference to a registry-owned `job` for the transitional
/// `#[repr(C)]` owners (`format_job`, `popup_data`) that still travel through
/// generated extern declarations. `job` itself is a native Rust type with no C
/// layout, so those owners must not embed `*mut job` directly.
#[repr(transparent)]
#[derive(Clone, Copy)]
pub struct JobHandle(*mut ::core::ffi::c_void);

impl JobHandle {
    pub const NULL: Self = Self(::core::ptr::null_mut());

    pub fn new(job: *mut job) -> Self {
        Self(job.cast())
    }

    pub fn get(self) -> *mut job {
        self.0.cast()
    }

    pub fn is_null(self) -> bool {
        self.0.is_null()
    }
}

pub type job_free_cb = Option<unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()>;
pub type job_complete_cb =
    Option<unsafe fn(*mut job, &mut crate::app::driver::IoContext<'_>) -> ()>;
pub type job_update_cb = Option<unsafe fn(*mut job, &mut crate::app::driver::IoContext<'_>) -> ()>;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_37(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_37 {
    pub const JOB_RUNNING: Self = Self(0);
    pub const JOB_DEAD: Self = Self(1);
    pub const JOB_CLOSED: Self = Self(2);
}
enum JobRelease {
    Close,
    Handoff(JobHandoffState),
}

enum JobHandoffState {
    Waiting(PendingContinuationId),
    Joined,
}

enum JobEndpointLease {
    Stream(TransportTaskResource),
    Pollable(PollableTaskResource),
}

#[derive(Default)]
pub(crate) struct JobRegistry {
    next_id: u64,
    jobs: Vec<Box<job>>,
}

impl JobRegistry {
    fn next_id(&mut self) -> Option<JobId> {
        self.next_id = self.next_id.checked_add(1)?;
        JobId::new(self.next_id)
    }

    fn insert(&mut self, job: Box<job>) -> *mut job {
        self.jobs.push(job);
        (&mut **self.jobs.last_mut().expect("inserted job disappeared")) as *mut job
    }

    fn get_mut(&mut self, job: *mut job) -> Option<&mut job> {
        self.jobs
            .iter_mut()
            .find(|candidate| std::ptr::eq(&***candidate, job))
            .map(Box::as_mut)
    }

    fn by_source_mut(&mut self, source: crate::runtime::flow::ResourceEpoch) -> Option<&mut job> {
        self.jobs
            .iter_mut()
            .find(|job| job.source == source)
            .map(Box::as_mut)
    }

    fn by_pid_mut(&mut self, pid: pid_t) -> Option<&mut job> {
        self.jobs
            .iter_mut()
            .find(|job| job.pid == pid)
            .map(Box::as_mut)
    }

    fn remove(&mut self, job: *mut job) -> Option<Box<job>> {
        let index = self
            .jobs
            .iter()
            .position(|candidate| std::ptr::eq(&**candidate, job))?;
        Some(self.jobs.swap_remove(index))
    }

    fn pointers(&mut self) -> Vec<*mut job> {
        self.jobs
            .iter_mut()
            .map(|job| (&mut **job) as *mut job)
            .collect()
    }
}
pub use crate::platform::libc_bindings::_PATH_BSHELL;
pub use crate::platform::libc_bindings::{
    AF_UNIX, PF_UNSPEC, SIG_BLOCK, SIG_SETMASK, SIGCONT, SIGTERM, SIGTTIN, SIGTTOU, TIOCSWINSZ,
};
pub const EV_READ: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const EV_WRITE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const JOB_NOWAIT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const JOB_KEEPWRITE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const JOB_PTY: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const JOB_DEFAULTSHELL: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const JOB_SHOWSTDERR: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;

unsafe fn prepare_job_environment_variant(
    environment: Option<&PreparedEnvironment>,
    pwd: PwdMode,
    shell: *const ::core::ffi::c_char,
    use_late_shell: bool,
) -> (
    Option<PreparedEnvironmentVariant>,
    Option<PreparedEnvironmentVariant>,
) {
    let base = match environment {
        Some(environment) => environment.variant(pwd).ok(),
        None => None,
    };
    let late_shell = if use_late_shell {
        match base.as_ref() {
            Some(base) => base.job_default_shell_variant(shell).ok(),
            None => None,
        }
    } else {
        None
    };
    (base, late_shell)
}

fn job_environment_view<'a>(
    base: Option<&'a PreparedEnvironmentVariant>,
    late_shell: Option<&'a PreparedEnvironmentVariant>,
    use_late_shell: bool,
) -> ChildEnvp<'a> {
    let Some(base) = base else {
        return ChildEnvp::failed();
    };
    let base_view = base.child_view();
    if use_late_shell {
        late_shell
            .map(PreparedEnvironmentVariant::child_view)
            .unwrap_or_else(ChildEnvp::failed)
    } else {
        base_view
    }
}

fn job_exec_view(prepared: Option<&PreparedExec<'_>>) -> JobEnvironment {
    prepared
        .map(|prepared| JobEnvironment::new(ChildExec::borrowed(prepared)))
        .unwrap_or_else(JobEnvironment::failed)
}

pub unsafe fn job_run(
    io: &mut IoContext<'_>,
    mut cmd: *const ::core::ffi::c_char,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
    mut e: *mut environ,
    mut s: *mut session,
    mut cwd: *const ::core::ffi::c_char,
    mut updatecb: job_update_cb,
    mut completecb: job_complete_cb,
    mut freecb: job_free_cb,
    mut data: *mut ::core::ffi::c_void,
    mut flags: ::core::ffi::c_int,
    mut sx: ::core::ffi::c_int,
    mut sy: ::core::ffi::c_int,
) -> *mut job {
    let mut job: *mut job = ::core::ptr::null_mut::<job>();
    let mut env: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut pid: pid_t = 0;
    let mut out: [::core::ffi::c_int; 2] = [0; 2];
    let mut master: ::core::ffi::c_int = 0;
    let mut shell: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut set: sigset_t = sigset_t { __val: [0; 16] };
    let mut oldset: sigset_t = sigset_t { __val: [0; 16] };
    let mut ws: winsize = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let mut tty: [::core::ffi::c_char; 32] = [0; 32];
    let mut argv0: *mut ::core::ffi::c_char = ::core::ptr::null_mut();
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();

    env = environ_for_session(s, (cfg_finished == 0) as ::core::ffi::c_int);
    if !e.is_null() {
        environ_copy(e, env);
    }
    if !flags & JOB_DEFAULTSHELL != 0 {
        shell = _PATH_BSHELL.as_ptr();
    } else {
        if !s.is_null() {
            oo = (*s).options;
        } else {
            oo = global_s_options;
        }
        shell = options_get_string(
            oo,
            b"default-shell\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if checkshell(shell) == 0 {
            shell = _PATH_BSHELL.as_ptr();
        }
    }

    argv0 = shell_argv0(shell, 0 as ::core::ffi::c_int);
    let mut command_argv = [argv0, c"-c".as_ptr().cast_mut(), cmd.cast_mut()];
    let prepared_argv = if cmd.is_null() {
        PreparedArgv::prepare(argc, argv).ok()
    } else {
        PreparedArgv::prepare(
            command_argv.len() as ::core::ffi::c_int,
            command_argv.as_mut_ptr(),
        )
        .ok()
    };
    let argv_view = prepared_argv
        .as_ref()
        .map(PreparedArgv::child_view)
        .unwrap_or_else(ChildArgv::failed);

    let home_candidate = if cwd.is_null() {
        HomeCandidate::Missing
    } else {
        find_home_candidate()
    };
    let prepared_home = match home_candidate {
        HomeCandidate::PasswordDatabase(home) => PreparedCString::copy(home).ok(),
        _ => None,
    };
    let home_view = match home_candidate {
        HomeCandidate::Cached(home) | HomeCandidate::ParentEnvironment(home) => {
            ChildCString::borrowed(home)
        }
        HomeCandidate::PasswordDatabase(home) => match prepared_home.as_ref() {
            Some(home) => home.child_view(),
            None => ChildCString::failed(home),
        },
        HomeCandidate::Missing => ChildCString::borrowed(::core::ptr::null()),
    };

    let prepared_environment = PreparedEnvironment::prepare(env).ok();
    let use_late_shell = !cmd.is_null() && flags & JOB_DEFAULTSHELL != 0;
    let (preserve_environment, preserve_shell_environment) = prepare_job_environment_variant(
        prepared_environment.as_ref(),
        PwdMode::Preserve,
        shell,
        use_late_shell,
    );
    let (requested_environment, requested_shell_environment) = if cwd.is_null() {
        (None, None)
    } else {
        prepare_job_environment_variant(
            prepared_environment.as_ref(),
            PwdMode::Set(cwd),
            shell,
            use_late_shell,
        )
    };
    let (home_environment, home_shell_environment) =
        if cwd.is_null() || home_view.pointer().is_null() {
            (None, None)
        } else {
            prepare_job_environment_variant(
                prepared_environment.as_ref(),
                PwdMode::Set(home_view.pointer()),
                shell,
                use_late_shell,
            )
        };
    let (root_environment, root_shell_environment) = if cwd.is_null() {
        (None, None)
    } else {
        prepare_job_environment_variant(
            prepared_environment.as_ref(),
            PwdMode::Set(b"/\0".as_ptr() as *const ::core::ffi::c_char),
            shell,
            use_late_shell,
        )
    };
    let preserve_view = job_environment_view(
        preserve_environment.as_ref(),
        preserve_shell_environment.as_ref(),
        use_late_shell,
    );
    let requested_view = job_environment_view(
        requested_environment.as_ref(),
        requested_shell_environment.as_ref(),
        use_late_shell,
    );
    let home_environment_view = job_environment_view(
        home_environment.as_ref(),
        home_shell_environment.as_ref(),
        use_late_shell,
    );
    let root_view = job_environment_view(
        root_environment.as_ref(),
        root_shell_environment.as_ref(),
        use_late_shell,
    );
    let shell_fallback = CStr::from_ptr(_PATH_BSHELL.as_ptr());
    let exec_program = if cmd.is_null() {
        if argv_view.prep_failed()
            || argv_view.pointers().is_null()
            || (*argv_view.pointers()).is_null()
        {
            None
        } else {
            Some(CStr::from_ptr(*argv_view.pointers()))
        }
    } else {
        Some(CStr::from_ptr(shell))
    };
    let preserve_path = exec_program
        .and_then(|program| PreparedExec::prepare_path_for(program, preserve_view).ok());
    let requested_path = exec_program
        .and_then(|program| PreparedExec::prepare_path_for(program, requested_view).ok());
    let home_path = exec_program
        .and_then(|program| PreparedExec::prepare_path_for(program, home_environment_view).ok());
    let root_path =
        exec_program.and_then(|program| PreparedExec::prepare_path_for(program, root_view).ok());
    let preserve_exec = preserve_path.as_ref().and_then(|path| {
        PreparedExec::prepare(argv_view, preserve_view, path, shell_fallback).ok()
    });
    let requested_exec = requested_path.as_ref().and_then(|path| {
        PreparedExec::prepare(argv_view, requested_view, path, shell_fallback).ok()
    });
    let home_exec = home_path.as_ref().and_then(|path| {
        PreparedExec::prepare(argv_view, home_environment_view, path, shell_fallback).ok()
    });
    let root_exec = root_path
        .as_ref()
        .and_then(|path| PreparedExec::prepare(argv_view, root_view, path, shell_fallback).ok());
    let environment_candidates = JobEnvironmentCandidates {
        preserve: job_exec_view(preserve_exec.as_ref()),
        requested: job_exec_view(requested_exec.as_ref()),
        home: job_exec_view(home_exec.as_ref()),
        root: job_exec_view(root_exec.as_ref()),
    };

    sigfillset(&raw mut set);
    sigprocmask(SIG_BLOCK, &raw mut set, &raw mut oldset);
    let signal_state = ExecSignalState::prepare(oldset);
    '_fail: {
        let spawn_data: JobSpawnData;
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::spawn__start!(|| crate::runtime::trace::SPAWN_JOB);
        if flags & JOB_PTY != 0 {
            memset(
                &raw mut ws as *mut ::core::ffi::c_void,
                0 as ::core::ffi::c_int,
                ::core::mem::size_of::<winsize>(),
            );
            ws.ws_col = sx as ::core::ffi::c_ushort;
            ws.ws_row = sy as ::core::ffi::c_ushort;
            spawn_data = JobSpawnData::prepare(
                signal_state,
                [-1, -1],
                true,
                flags & JOB_SHOWSTDERR != 0,
                cwd,
                home_view,
                environment_candidates,
            );
            pid = fdforkpty(
                ptm_fd,
                &raw mut master,
                &raw mut tty as *mut ::core::ffi::c_char,
                ::core::ptr::null_mut::<termios>(),
                &raw mut ws,
            );
        } else if socketpair(
            AF_UNIX,
            __socket_type::SOCK_STREAM.0 as ::core::ffi::c_int,
            PF_UNSPEC,
            &raw mut out as *mut ::core::ffi::c_int,
        ) != 0 as ::core::ffi::c_int
        {
            #[cfg(feature = "usdt-probes")]
            {
                let spawn_error = *__errno_location();
                crate::runtime::trace::probes::spawn__parent!(|| (
                    crate::runtime::trace::SPAWN_JOB,
                    -1,
                    spawn_error,
                ));
            }
            break '_fail;
        } else {
            spawn_data = JobSpawnData::prepare(
                signal_state,
                out,
                false,
                flags & JOB_SHOWSTDERR != 0,
                cwd,
                home_view,
                environment_candidates,
            );
            pid = fork() as pid_t;
        }
        #[cfg(feature = "usdt-probes")]
        if pid == -1 {
            let spawn_error = *__errno_location();
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_JOB,
                -1,
                spawn_error,
            ));
        }
        if pid != 0 {
            if cmd.is_null() {
                cmd_log_argv(
                    argc,
                    argv,
                    b"%s:\0".as_ptr() as *const ::core::ffi::c_char,
                    b"job_run\0".as_ptr() as *const ::core::ffi::c_char,
                );
                log_debug(
                    b"%s: cwd=%s, shell=%s\0".as_ptr() as *const ::core::ffi::c_char,
                    b"job_run\0".as_ptr() as *const ::core::ffi::c_char,
                    if cwd.is_null() {
                        b"\0".as_ptr() as *const ::core::ffi::c_char
                    } else {
                        cwd
                    },
                    shell,
                );
            } else {
                log_debug(
                    b"%s: cmd=%s, cwd=%s, shell=%s\0".as_ptr() as *const ::core::ffi::c_char,
                    b"job_run\0".as_ptr() as *const ::core::ffi::c_char,
                    cmd,
                    if cwd.is_null() {
                        b"\0".as_ptr() as *const ::core::ffi::c_char
                    } else {
                        cwd
                    },
                    shell,
                );
            }
        }
        match pid {
            -1 => {
                if !flags & JOB_PTY != 0 {
                    close(out[0usize]);
                    close(out[1usize]);
                }
            }
            0 => {
                job_child_exec(&spawn_data);
            }
            _ => {
                #[cfg(feature = "usdt-probes")]
                crate::runtime::trace::probes::spawn__parent!(|| (
                    crate::runtime::trace::SPAWN_JOB,
                    pid,
                    0,
                ));
                sigprocmask(
                    SIG_SETMASK,
                    &raw mut oldset,
                    ::core::ptr::null_mut::<sigset_t>(),
                );
                environ_free(env);
                free(argv0 as *mut ::core::ffi::c_void);
                let command = if !cmd.is_null() {
                    CStr::from_ptr(cmd).to_owned()
                } else {
                    let raw = cmd_stringify_argv(argc, argv);
                    let command = CStr::from_ptr(raw).to_owned();
                    free(raw.cast());
                    command
                };
                let Some(id) = io.jobs.next_id() else {
                    kill(pid, SIGTERM);
                    if flags & JOB_PTY != 0 {
                        close(master);
                    } else {
                        close(out[0]);
                        close(out[1]);
                    }
                    return ::core::ptr::null_mut();
                };
                let (resource, source, transport, task_kind) = if flags & JOB_PTY != 0 {
                    // Upstream job_run: the PTY master must be nonblocking before
                    // it is polled, same as the socketpair path below.
                    setblocking(master, 0);
                    let descriptor = OwnedFd::from_raw_fd(master);
                    let resource = match io
                        .resources_mut()
                        .try_register(UnregisteredResource::Fd(descriptor), ModelLink::Job(id))
                    {
                        Ok(resource) => resource,
                        Err(error) => {
                            drop(error.into_resource());
                            kill(pid, SIGTERM);
                            return ::core::ptr::null_mut();
                        }
                    };
                    let source = io
                        .resources()
                        .source(resource)
                        .expect("new job PTY has no epoch");
                    let lease = io
                        .resources()
                        .try_lease_pollable(resource)
                        .expect("new job PTY could not be leased");
                    (
                        resource,
                        source,
                        JobEndpointLease::Pollable(lease),
                        IoTaskKind::Pollable,
                    )
                } else {
                    close(out[1]);
                    let stream = StdUnixStream::from_raw_fd(out[0]);
                    if stream.set_nonblocking(true).is_err() {
                        kill(pid, SIGTERM);
                        return ::core::ptr::null_mut();
                    }
                    let stream = match UnixStream::from_std(stream) {
                        Ok(stream) => stream,
                        Err(_) => {
                            kill(pid, SIGTERM);
                            return ::core::ptr::null_mut();
                        }
                    };
                    let resource = match io
                        .resources_mut()
                        .try_register(UnregisteredResource::Stream(stream), ModelLink::Job(id))
                    {
                        Ok(resource) => resource,
                        Err(error) => {
                            drop(error.into_resource());
                            kill(pid, SIGTERM);
                            return ::core::ptr::null_mut();
                        }
                    };
                    let source = io
                        .resources()
                        .source(resource)
                        .expect("new job stream has no epoch");
                    let lease = io
                        .resources()
                        .try_lease_transport(resource)
                        .expect("new job stream could not be leased");
                    (
                        resource,
                        source,
                        JobEndpointLease::Stream(lease),
                        IoTaskKind::Transport,
                    )
                };
                let (output, output_receiver) = job_output_channel();
                let (control, control_receiver) = watch::channel(JobControl::Running);
                let producer = ResourceFlowProducer::new(source, io.data_entry());
                let transport = match transport {
                    JobEndpointLease::Stream(lease) => JobTransport::stream(
                        source,
                        lease,
                        output_receiver,
                        io.job_events(),
                        control_receiver,
                        flags & JOB_KEEPWRITE != 0,
                        producer,
                    ),
                    JobEndpointLease::Pollable(lease) => JobTransport::pollable(
                        source,
                        lease,
                        output_receiver,
                        io.job_events(),
                        control_receiver,
                        flags & JOB_KEEPWRITE != 0,
                        producer,
                    ),
                };
                if io
                    .try_spawn_io_task(TaskMetadata::new(source, task_kind), transport.run())
                    .is_err()
                {
                    let _ = io
                        .resources_mut()
                        .begin_quiesce(resource, QuiesceIntent::Close);
                    let _ = io.resources_mut().finish_quiesce(resource);
                    kill(pid, SIGTERM);
                    return ::core::ptr::null_mut();
                }
                let mut native_job = Box::new(job {
                    id,
                    state: C2Rust_Unnamed_37::JOB_RUNNING,
                    flags,
                    command,
                    pid,
                    tty: [0; 32],
                    status: 0,
                    updatecb,
                    completecb,
                    freecb,
                    data,
                    resource,
                    source,
                    output,
                    control,
                    input: Vec::new(),
                    terminal: None,
                    child_reaped: false,
                    release: None,
                    pending_resize: None,
                });
                if flags & JOB_PTY != 0 {
                    strlcpy(
                        native_job.tty.as_mut_ptr(),
                        tty.as_ptr(),
                        native_job.tty.len(),
                    );
                }
                job = io.jobs.insert(native_job);
                log_debug(
                    b"run job %p: %s, pid %ld\0".as_ptr() as *const ::core::ffi::c_char,
                    job,
                    (*job).command.as_ptr(),
                    (*job).pid as ::core::ffi::c_long,
                );
                return job;
            }
        }
    }
    sigprocmask(
        SIG_SETMASK,
        &raw mut oldset,
        ::core::ptr::null_mut::<sigset_t>(),
    );
    environ_free(env);
    free(argv0 as *mut ::core::ffi::c_void);
    return ::core::ptr::null_mut::<job>();
}
pub struct JobTransfer {
    pub pid: pid_t,
    pub tty: [::core::ffi::c_char; 32],
    pub endpoint: HandoffEndpoint,
    pub output: Vec<u8>,
}

#[derive(Debug)]
pub enum JobTransferError {
    Resource(ResourceOperationError),
    ContinuationRegistration(ContinuationRegistrationError),
    ContinuationFailed(ContinuationFailure),
}

impl From<ResourceOperationError> for JobTransferError {
    fn from(error: ResourceOperationError) -> Self {
        Self::Resource(error)
    }
}

impl From<ContinuationRegistrationError> for JobTransferError {
    fn from(error: ContinuationRegistrationError) -> Self {
        Self::ContinuationRegistration(error)
    }
}

pub unsafe fn job_transfer(
    io: &mut IoContext<'_>,
    pointer: *mut job,
) -> Result<Option<JobTransfer>, JobTransferError> {
    let (resource, source, pid, tty, release, terminal) = {
        let Some(job) = io.jobs.get_mut(pointer) else {
            return Err(ResourceOperationError::MissingResource.into());
        };
        (
            job.resource,
            job.source,
            job.pid,
            job.tty,
            job.release.as_ref().map(|release| match release {
                JobRelease::Close => None,
                JobRelease::Handoff(JobHandoffState::Waiting(id)) => Some(Ok(*id)),
                JobRelease::Handoff(JobHandoffState::Joined) => Some(Err(())),
            }),
            job.terminal.is_some(),
        )
    };

    let handoff_state = match release {
        None => {
            let id = PendingContinuationId::new((*pointer).id.get())
                .expect("job identity produced a zero continuation");
            io.try_register_continuation(id, source)?;
            if let Err(error) = io
                .resources_mut()
                .begin_quiesce(resource, QuiesceIntent::Handoff)
            {
                io.remove_pending_continuation(id);
                return Err(error.into());
            }
            log_debug(
                b"transfer job %p: %s\0".as_ptr().cast(),
                pointer,
                (*pointer).command.as_ptr(),
            );
            let job = io
                .jobs
                .get_mut(pointer)
                .expect("job disappeared while starting handoff");
            job.release = Some(JobRelease::Handoff(JobHandoffState::Waiting(id)));
            let _ = job.control.send(JobControl::Handoff);
            return Ok(None);
        }
        Some(None) => {
            return Err(ResourceOperationError::InvalidLifecycle(
                io.resources().lifecycle(resource)?,
            )
            .into());
        }
        Some(Some(Ok(id))) => JobHandoffState::Waiting(id),
        Some(Some(Err(()))) => JobHandoffState::Joined,
    };

    if !terminal {
        return Ok(None);
    }
    if let JobHandoffState::Waiting(id) = handoff_state {
        match io.take_continuation_outcome(id) {
            None => return Ok(None),
            Some(ContinuationOutcome::Failed(failure)) => {
                return Err(JobTransferError::ContinuationFailed(failure));
            }
            Some(ContinuationOutcome::Completed) => {
                io.jobs
                    .get_mut(pointer)
                    .expect("job disappeared after handoff join")
                    .release = Some(JobRelease::Handoff(JobHandoffState::Joined));
            }
        }
    }

    let QuiesceOutcome::HandedOff(endpoint) = io.resources_mut().finish_quiesce(resource)? else {
        return Err(ResourceOperationError::WrongResourceKind.into());
    };
    let output = io
        .jobs
        .get_mut(pointer)
        .map(|job| std::mem::take(&mut job.input))
        .unwrap_or_default();
    finalize_job(io, pointer);
    Ok(Some(JobTransfer {
        pid,
        tty,
        endpoint,
        output,
    }))
}

pub unsafe fn job_free(pointer: *mut job) {
    let job = &mut *pointer;
    log_debug(
        b"free job %p: %s\0".as_ptr().cast(),
        pointer,
        job.command.as_ptr(),
    );
    if job.release.is_some() {
        return;
    }
    job.release = Some(JobRelease::Close);
    if job.pid != -1 {
        kill(job.pid, SIGTERM);
    }
    let _ = job.control.send(JobControl::Close);
}

pub unsafe fn job_resize(pointer: *mut job, sx: u_int, sy: u_int) {
    if !(*pointer).flags & JOB_PTY != 0 {
        return;
    }
    log_debug(
        b"resize job %p: %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        pointer,
        sx,
        sy,
    );
    (*pointer).pending_resize = Some((sx, sy));
}

pub unsafe fn job_check_died(io: &mut IoContext<'_>, pid: pid_t, status: ::core::ffi::c_int) {
    let Some(job) = io.jobs.by_pid_mut(pid) else {
        return;
    };
    if status & 0xff as ::core::ffi::c_int == 0x7f as ::core::ffi::c_int {
        if (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int == SIGTTIN
            || (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int == SIGTTOU
        {
            return;
        }
        killpg(job.pid, SIGCONT);
        return;
    }
    log_debug(
        b"job died %p: %s, pid %ld\0".as_ptr() as *const ::core::ffi::c_char,
        job as *mut job,
        job.command.as_ptr(),
        job.pid as ::core::ffi::c_long,
    );
    job.status = status;
    job.child_reaped = true;
    job.pid = -1;
    if job.terminal.is_some() {
        job.state = C2Rust_Unnamed_37::JOB_CLOSED;
    } else {
        job.state = C2Rust_Unnamed_37::JOB_DEAD;
    }
}

pub unsafe fn job_get_status(pointer: *mut job) -> ::core::ffi::c_int {
    (*pointer).status
}

pub unsafe fn job_get_data(pointer: *mut job) -> *mut ::core::ffi::c_void {
    (*pointer).data
}

pub unsafe fn job_take_output(pointer: *mut job) -> Vec<u8> {
    std::mem::take(&mut (*pointer).input)
}

pub unsafe fn job_take_lines(pointer: *mut job) -> Vec<Vec<u8>> {
    let input = &mut (*pointer).input;
    let mut lines = Vec::new();
    let mut consumed = 0;
    for (index, byte) in input.iter().enumerate() {
        if *byte == b'\n' {
            let mut line = input[consumed..index].to_vec();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            lines.push(line);
            consumed = index + 1;
        }
    }
    input.drain(..consumed);
    lines
}

pub unsafe fn job_write(
    pointer: *mut job,
    bytes: &[u8],
) -> Result<(), mpsc::error::TrySendError<Vec<u8>>> {
    let bytes = bytes.to_vec();
    if (*pointer).release.is_some() {
        return Err(mpsc::error::TrySendError::Closed(bytes));
    }
    (*pointer).output.try_send(bytes)
}

pub unsafe fn job_kill_all(io: &mut IoContext<'_>) {
    for job in &mut io.jobs.jobs {
        if job.pid != -1 {
            kill(job.pid, SIGTERM);
        }
        let _ = job.control.send(JobControl::Close);
    }
}

pub unsafe fn job_still_running(io: &IoContext<'_>) -> ::core::ffi::c_int {
    for job in &io.jobs.jobs {
        if !job.flags & JOB_NOWAIT != 0 && job.state.0 == C2Rust_Unnamed_37::JOB_RUNNING.0 {
            return 1 as ::core::ffi::c_int;
        }
    }
    0
}

pub unsafe fn job_print_summary(
    io: &IoContext<'_>,
    mut item: *mut cmdq_item,
    mut blank: ::core::ffi::c_int,
) {
    let mut n: u_int = 0 as u_int;
    for job in &io.jobs.jobs {
        if blank != 0 {
            cmdq_print(
                item,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
            );
            blank = 0 as ::core::ffi::c_int;
        }
        cmdq_print(
            item,
            b"Job %u: %s [fd=%d, pid=%ld, status=%d]\0".as_ptr() as *const ::core::ffi::c_char,
            n,
            job.command.as_ptr(),
            io.resources()
                .descriptor(job.resource)
                .map_or(-1, |fd| fd.as_raw_fd()),
            job.pid as ::core::ffi::c_long,
            job.status,
        );
        n = n.wrapping_add(1);
    }
}

pub(crate) unsafe fn job_dispatch(driver: &mut crate::app::driver::RoleDriver) {
    driver.dispatch_job_turn(|io, event| unsafe { dispatch_job_event(io, event) });
    let pointers = driver.io_context().jobs.pointers();
    for pointer in pointers {
        drive_job(&mut driver.io_context(), pointer);
    }
}

unsafe fn dispatch_job_event(io: &mut IoContext<'_>, event: JobDriverEvent) {
    let source = match &event {
        JobDriverEvent::Output { source, .. }
        | JobDriverEvent::WriteProgress { source, .. }
        | JobDriverEvent::Terminal { source, .. } => *source,
    };
    let (pointer, update) = {
        let Some(job) = io.jobs.by_source_mut(source) else {
            return;
        };
        let pointer = job as *mut job;
        if matches!(job.release, Some(JobRelease::Close)) {
            if let JobDriverEvent::Terminal { cause, .. } = event {
                job.terminal = Some(cause);
            }
            return;
        }
        let update = match event {
            JobDriverEvent::Output { bytes, .. } => {
                job.input.extend_from_slice(&bytes);
                job.updatecb
            }
            JobDriverEvent::WriteProgress { .. } => None,
            JobDriverEvent::Terminal { cause, .. } => {
                job.terminal = Some(cause);
                job.state = C2Rust_Unnamed_37::JOB_CLOSED;
                None
            }
        };
        (pointer, update)
    };
    if let Some(update) = update {
        update(pointer, io);
    }
}

unsafe fn drive_job(io: &mut IoContext<'_>, pointer: *mut job) {
    if let Some((sx, sy)) = io
        .jobs
        .get_mut(pointer)
        .and_then(|job| job.pending_resize.take())
    {
        let mut ws = winsize {
            ws_row: sy as ::core::ffi::c_ushort,
            ws_col: sx as ::core::ffi::c_ushort,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        if let Ok(fd) = io.resources().descriptor((*pointer).resource)
            && ioctl(
                fd.as_raw_fd(),
                TIOCSWINSZ as ::core::ffi::c_ulong,
                &raw mut ws,
            ) == -1
        {
            fatal(b"ioctl failed\0".as_ptr().cast());
        }
    }
    let (source, resource, release, complete, ready) = {
        let Some(job) = io.jobs.get_mut(pointer) else {
            return;
        };
        (
            job.source,
            job.resource,
            job.release.as_ref().map(|release| match release {
                JobRelease::Close => 1,
                JobRelease::Handoff(_) => 2,
            }),
            job.completecb,
            job.terminal.is_some() && job.child_reaped,
        )
    };
    if io.resources().has_task(source) || release == Some(2) {
        return;
    }
    if release == Some(1) {
        if matches!(
            io.resources().lifecycle(resource),
            Ok(crate::runtime::io::ResourceLifecycle::Active)
        ) {
            let _ = io
                .resources_mut()
                .begin_quiesce(resource, QuiesceIntent::Close);
        }
        if io.resources_mut().finish_quiesce(resource).is_ok() {
            finalize_job(io, pointer);
        }
        return;
    }
    if !ready {
        return;
    }
    if let Some(complete) = complete {
        complete(pointer, io);
    }
    let _ = io
        .resources_mut()
        .begin_quiesce(resource, QuiesceIntent::Close);
    if io.resources_mut().finish_quiesce(resource).is_ok() {
        finalize_job(io, pointer);
    }
}

unsafe fn finalize_job(io: &mut IoContext<'_>, pointer: *mut job) {
    let Some(job) = io.jobs.remove(pointer) else {
        return;
    };
    if let Some(freecb) = job.freecb
        && !job.data.is_null()
    {
        freecb(job.data);
    }
}
