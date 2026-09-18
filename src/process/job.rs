use crate::src::platform::libc_bindings::{
    close, fork, free, ioctl, kill, killpg, memset, shutdown, sigfillset,
    sigprocmask, socketpair, strlcpy,
};
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::tty::tty;
use crate::src::process::{
    ChildArgv, ChildCString, ChildEnvp, ExecSignalState, JobEnvironment,
    JobEnvironmentCandidates, JobSpawnData, PreparedArgv, PreparedCString, PreparedEnvironment,
    PreparedEnvironmentVariant, PwdMode, job_child_exec,
};
use crate::src::app::tmux::{HomeCandidate, find_home_candidate, shell_argv0};
use crate::src::environment::{environ, environ_copy, environ_free};

pub use crate::src::command::arguments::args;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::config::options::options;
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, window_pane};
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;


unsafe extern "C" {
    #[link_name = "soma_evbuffer_get_length"]
    unsafe fn evbuffer_get_length(buf: *const evbuffer) -> size_t;
    #[link_name = "soma_bufferevent_free"]
    unsafe fn bufferevent_free(bufev: *mut bufferevent);
    #[link_name = "soma_bufferevent_get_output"]
    unsafe fn bufferevent_get_output(bufev: *mut bufferevent) -> *mut evbuffer;
    #[link_name = "soma_bufferevent_enable"]
    unsafe fn bufferevent_enable(
        bufev: *mut bufferevent,
        event: ::core::ffi::c_short,
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_bufferevent_disable"]
    unsafe fn bufferevent_disable(
        bufev: *mut bufferevent,
        event: ::core::ffi::c_short,
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_bufferevent_new"]
    unsafe fn bufferevent_new(
        fd: ::core::ffi::c_int,
        readcb: bufferevent_data_cb,
        writecb: bufferevent_data_cb,
        errorcb: bufferevent_event_cb,
        cbarg: *mut ::core::ffi::c_void,
    ) -> *mut bufferevent;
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
    unsafe fn environ_for_session(
        _: *mut session,
        _: ::core::ffi::c_int,
    ) -> *mut environ;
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
pub use crate::src::platform::libc_bindings::{
    pid_t,
    sigset_t, size_t, termios, timeval, u_char, u_int, u_short, winsize, __socket_type, SocketShutdown as C2Rust_Unnamed,
};
pub use crate::runtime::{bufferevent, bufferevent_data_cb, bufferevent_event_cb, evbuffer, event};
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
pub type overlay_resize_cb = Option<
    unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> (),
>;
pub type overlay_free_cb = Option<
    unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> (),
>;
pub type overlay_key_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *mut ::core::ffi::c_void,
        *mut key_event,
    ) -> ::core::ffi::c_int,
>;
pub type key_code = ::core::ffi::c_ulonglong;
pub type overlay_draw_cb = Option<
    unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> (),
>;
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
pub struct job {
    pub state: C2Rust_Unnamed_37,
    pub flags: ::core::ffi::c_int,
    pub cmd: *mut ::core::ffi::c_char,
    pub pid: pid_t,
    pub tty: [::core::ffi::c_char; 32],
    pub status: ::core::ffi::c_int,
    pub fd: ::core::ffi::c_int,
    pub event: *mut bufferevent,
    pub updatecb: job_update_cb,
    pub completecb: job_complete_cb,
    pub freecb: job_free_cb,
    pub data: *mut ::core::ffi::c_void,
    pub entry: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub le_next: *mut job,
    pub le_prev: *mut *mut job,
}
pub type job_free_cb = Option<unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()>;
pub type job_complete_cb = Option<unsafe extern "C" fn(*mut job) -> ()>;
pub type job_update_cb = Option<unsafe extern "C" fn(*mut job) -> ()>;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_37(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_37 {
    pub const JOB_RUNNING: Self = Self(0);
    pub const JOB_DEAD: Self = Self(1);
    pub const JOB_CLOSED: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct joblist {
    pub lh_first: *mut job,
}
pub use crate::src::platform::libc_bindings::{
    AF_UNIX, PF_UNSPEC, SIGCONT, SIGTERM, SIGTTIN, SIGTTOU,
    SIG_BLOCK, SIG_SETMASK, TIOCSWINSZ,
};
pub use crate::src::platform::libc_bindings::_PATH_BSHELL;
pub const EV_READ: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const EV_WRITE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const JOB_NOWAIT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const JOB_KEEPWRITE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const JOB_PTY: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const JOB_DEFAULTSHELL: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const JOB_SHOWSTDERR: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
static mut all_jobs: joblist = joblist {
    lh_first: ::core::ptr::null_mut::<job>(),
};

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

fn job_environment_views(
    base: Option<&PreparedEnvironmentVariant>,
    late_shell: Option<&PreparedEnvironmentVariant>,
    use_late_shell: bool,
) -> JobEnvironment {
    let Some(base) = base else {
        return JobEnvironment::failed();
    };
    let base_view = base.child_view();
    let late_shell_view = if use_late_shell {
        late_shell
            .map(PreparedEnvironmentVariant::child_view)
            .unwrap_or_else(ChildEnvp::failed)
    } else {
        base_view
    };
    JobEnvironment::new(base_view, late_shell_view)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn job_run(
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
    let mut shell: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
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
    let prepared_argv = if cmd.is_null() {
        PreparedArgv::prepare(argc, argv).ok()
    } else {
        None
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
    let environment_candidates = JobEnvironmentCandidates {
        preserve: job_environment_views(
            preserve_environment.as_ref(),
            preserve_shell_environment.as_ref(),
            use_late_shell,
        ),
        requested: job_environment_views(
            requested_environment.as_ref(),
            requested_shell_environment.as_ref(),
            use_late_shell,
        ),
        home: job_environment_views(
            home_environment.as_ref(),
            home_shell_environment.as_ref(),
            use_late_shell,
        ),
        root: job_environment_views(
            root_environment.as_ref(),
            root_shell_environment.as_ref(),
            use_late_shell,
        ),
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
                cmd,
                shell,
                ChildCString::borrowed(argv0),
                argv_view,
                signal_state,
                [-1, -1],
                true,
                flags & JOB_SHOWSTDERR != 0,
                cwd,
                home_view,
                environment_candidates,
                use_late_shell,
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
                cmd,
                shell,
                ChildCString::borrowed(argv0),
                argv_view,
                signal_state,
                out,
                false,
                flags & JOB_SHOWSTDERR != 0,
                cwd,
                home_view,
                environment_candidates,
                use_late_shell,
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
                    b"%s: cmd=%s, cwd=%s, shell=%s\0".as_ptr()
                        as *const ::core::ffi::c_char,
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
                job = xcalloc(1 as size_t, ::core::mem::size_of::<job>()) as *mut job;
                (*job).state = C2Rust_Unnamed_37::JOB_RUNNING;
                (*job).flags = flags;
                if !cmd.is_null() {
                    (*job).cmd = xstrdup(cmd);
                } else {
                    (*job).cmd = cmd_stringify_argv(argc, argv);
                }
                (*job).pid = pid;
                if flags & JOB_PTY != 0 {
                    strlcpy(
                        &raw mut (*job).tty as *mut ::core::ffi::c_char,
                        &raw mut tty as *mut ::core::ffi::c_char,
                        ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
                    );
                }
                (*job).status = 0 as ::core::ffi::c_int;
                (*job).entry.le_next = all_jobs.lh_first;
                if !(*job).entry.le_next.is_null() {
                    (*all_jobs.lh_first).entry.le_prev = &raw mut (*job).entry.le_next;
                }
                all_jobs.lh_first = job;
                (*job).entry.le_prev = &raw mut all_jobs.lh_first;
                (*job).updatecb = updatecb;
                (*job).completecb = completecb;
                (*job).freecb = freecb;
                (*job).data = data;
                if !flags & JOB_PTY != 0 {
                    close(out[1usize]);
                    (*job).fd = out[0usize];
                } else {
                    (*job).fd = master;
                }
                setblocking((*job).fd, 0 as ::core::ffi::c_int);
                (*job).event = bufferevent_new(
                    (*job).fd,
                    Some(
                        job_read_callback
                            as unsafe extern "C" fn(
                                *mut bufferevent,
                                *mut ::core::ffi::c_void,
                            ) -> (),
                    ),
                    Some(
                        job_write_callback
                            as unsafe extern "C" fn(
                                *mut bufferevent,
                                *mut ::core::ffi::c_void,
                            ) -> (),
                    ),
                    Some(
                        job_error_callback
                            as unsafe extern "C" fn(
                                *mut bufferevent,
                                ::core::ffi::c_short,
                                *mut ::core::ffi::c_void,
                            ) -> (),
                    ),
                    job as *mut ::core::ffi::c_void,
                );
                if (*job).event.is_null() {
                    fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
                }
                bufferevent_enable(
                    (*job).event,
                    (EV_READ | EV_WRITE) as ::core::ffi::c_short,
                );
                log_debug(
                    b"run job %p: %s, pid %ld\0".as_ptr() as *const ::core::ffi::c_char,
                    job,
                    (*job).cmd,
                    (*job).pid as ::core::ffi::c_long,
                );
                return job;
            }
        }
    }
    sigprocmask(SIG_SETMASK, &raw mut oldset, ::core::ptr::null_mut::<sigset_t>());
    environ_free(env);
    free(argv0 as *mut ::core::ffi::c_void);
    return ::core::ptr::null_mut::<job>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn job_transfer(
    mut job: *mut job,
    mut pid: *mut pid_t,
    mut tty: *mut ::core::ffi::c_char,
    mut ttylen: size_t,
) -> ::core::ffi::c_int {
    let mut fd: ::core::ffi::c_int = (*job).fd;
    log_debug(
        b"transfer job %p: %s\0".as_ptr() as *const ::core::ffi::c_char,
        job,
        (*job).cmd,
    );
    if !pid.is_null() {
        *pid = (*job).pid;
    }
    if !tty.is_null() {
        strlcpy(tty, &raw mut (*job).tty as *mut ::core::ffi::c_char, ttylen);
    }
    if !(*job).entry.le_next.is_null() {
        (*(*job).entry.le_next).entry.le_prev = (*job).entry.le_prev;
    }
    *(*job).entry.le_prev = (*job).entry.le_next;
    free((*job).cmd as *mut ::core::ffi::c_void);
    if (*job).freecb.is_some() && !(*job).data.is_null() {
        (*job).freecb.expect("non-null function pointer")((*job).data);
    }
    if !(*job).event.is_null() {
        bufferevent_free((*job).event);
    }
    free(job as *mut ::core::ffi::c_void);
    return fd;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn job_free(mut job: *mut job) {
    log_debug(
        b"free job %p: %s\0".as_ptr() as *const ::core::ffi::c_char,
        job,
        (*job).cmd,
    );
    if !(*job).entry.le_next.is_null() {
        (*(*job).entry.le_next).entry.le_prev = (*job).entry.le_prev;
    }
    *(*job).entry.le_prev = (*job).entry.le_next;
    free((*job).cmd as *mut ::core::ffi::c_void);
    if (*job).freecb.is_some() && !(*job).data.is_null() {
        (*job).freecb.expect("non-null function pointer")((*job).data);
    }
    if (*job).pid != -1 as ::core::ffi::c_int {
        kill((*job).pid, SIGTERM);
    }
    if !(*job).event.is_null() {
        bufferevent_free((*job).event);
    }
    if (*job).fd != -1 as ::core::ffi::c_int {
        close((*job).fd);
    }
    free(job as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn job_resize(mut job: *mut job, mut sx: u_int, mut sy: u_int) {
    let mut ws: winsize = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    if (*job).fd == -1 as ::core::ffi::c_int || !(*job).flags & JOB_PTY != 0 {
        return;
    }
    log_debug(
        b"resize job %p: %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        job,
        sx,
        sy,
    );
    memset(
        &raw mut ws as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<winsize>(),
    );
    ws.ws_col = sx as ::core::ffi::c_ushort;
    ws.ws_row = sy as ::core::ffi::c_ushort;
    if ioctl((*job).fd, TIOCSWINSZ as ::core::ffi::c_ulong, &raw mut ws)
        == -1 as ::core::ffi::c_int
    {
        fatal(b"ioctl failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
}
unsafe extern "C" fn job_read_callback(
    _bufev: *mut bufferevent,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut job: *mut job = data as *mut job;
    if (*job).updatecb.is_some() {
        (*job).updatecb.expect("non-null function pointer")(job);
    }
}
unsafe extern "C" fn job_write_callback(
    _bufev: *mut bufferevent,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut job: *mut job = data as *mut job;
    let mut len: size_t = evbuffer_get_length(
        bufferevent_get_output((*job).event) as *const evbuffer,
    );
    log_debug(
        b"job write %p: %s, pid %ld, output left %zu\0".as_ptr()
            as *const ::core::ffi::c_char,
        job,
        (*job).cmd,
        (*job).pid as ::core::ffi::c_long,
        len,
    );
    if len == 0 as size_t && !(*job).flags & JOB_KEEPWRITE != 0 {
        shutdown((*job).fd, C2Rust_Unnamed::SHUT_WR.0 as ::core::ffi::c_int);
        bufferevent_disable((*job).event, EV_WRITE as ::core::ffi::c_short);
    }
}
unsafe extern "C" fn job_error_callback(
    _bufev: *mut bufferevent,
    _events: ::core::ffi::c_short,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut job: *mut job = data as *mut job;
    log_debug(
        b"job error %p: %s, pid %ld\0".as_ptr() as *const ::core::ffi::c_char,
        job,
        (*job).cmd,
        (*job).pid as ::core::ffi::c_long,
    );
    if (*job).state.0 == C2Rust_Unnamed_37::JOB_DEAD.0 {
        if (*job).completecb.is_some() {
            (*job).completecb.expect("non-null function pointer")(job);
        }
        job_free(job);
    } else {
        bufferevent_disable((*job).event, EV_READ as ::core::ffi::c_short);
        (*job).state = C2Rust_Unnamed_37::JOB_CLOSED;
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn job_check_died(mut pid: pid_t, mut status: ::core::ffi::c_int) {
    let mut job: *mut job = ::core::ptr::null_mut::<job>();
    job = all_jobs.lh_first;
    while !job.is_null() {
        if pid == (*job).pid {
            break;
        }
        job = (*job).entry.le_next;
    }
    if job.is_null() {
        return;
    }
    if status & 0xff as ::core::ffi::c_int == 0x7f as ::core::ffi::c_int {
        if (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int == SIGTTIN
            || (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int
                == SIGTTOU
        {
            return;
        }
        killpg((*job).pid, SIGCONT);
        return;
    }
    log_debug(
        b"job died %p: %s, pid %ld\0".as_ptr() as *const ::core::ffi::c_char,
        job,
        (*job).cmd,
        (*job).pid as ::core::ffi::c_long,
    );
    (*job).status = status;
    if (*job).state.0 == C2Rust_Unnamed_37::JOB_CLOSED.0 {
        if (*job).completecb.is_some() {
            (*job).completecb.expect("non-null function pointer")(job);
        }
        job_free(job);
    } else {
        (*job).pid = -1 as ::core::ffi::c_int as pid_t;
        (*job).state = C2Rust_Unnamed_37::JOB_DEAD;
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn job_get_status(mut job: *mut job) -> ::core::ffi::c_int {
    return (*job).status;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn job_get_data(mut job: *mut job) -> *mut ::core::ffi::c_void {
    return (*job).data;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn job_get_event(mut job: *mut job) -> *mut bufferevent {
    return (*job).event;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn job_kill_all() {
    let mut job: *mut job = ::core::ptr::null_mut::<job>();
    job = all_jobs.lh_first;
    while !job.is_null() {
        if (*job).pid != -1 as ::core::ffi::c_int {
            kill((*job).pid, SIGTERM);
        }
        job = (*job).entry.le_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn job_still_running() -> ::core::ffi::c_int {
    let mut job: *mut job = ::core::ptr::null_mut::<job>();
    job = all_jobs.lh_first;
    while !job.is_null() {
        if !(*job).flags & JOB_NOWAIT != 0
            && (*job).state.0 == C2Rust_Unnamed_37::JOB_RUNNING.0
        {
            return 1 as ::core::ffi::c_int;
        }
        job = (*job).entry.le_next;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn job_print_summary(
    mut item: *mut cmdq_item,
    mut blank: ::core::ffi::c_int,
) {
    let mut job: *mut job = ::core::ptr::null_mut::<job>();
    let mut n: u_int = 0 as u_int;
    job = all_jobs.lh_first;
    while !job.is_null() {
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
            b"Job %u: %s [fd=%d, pid=%ld, status=%d]\0".as_ptr()
                as *const ::core::ffi::c_char,
            n,
            (*job).cmd,
            (*job).fd,
            (*job).pid as ::core::ffi::c_long,
            (*job).status,
        );
        n = n.wrapping_add(1);
        job = (*job).entry.le_next;
    }
}
