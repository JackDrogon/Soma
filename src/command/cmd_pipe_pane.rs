pub use crate::app::server_client::{client, key_event, mouse_event};
use std::ffi::{CStr, CString};

pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::libc_bindings::{
    __errno_location, _PATH_BSHELL, close, environ as libc_environ, fork, free, memcpy, sigfillset,
    sigprocmask, socketpair, strerror,
};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::{ChildEnvp, PipePaneSpawnData, PreparedArgv, pipe_pane_child_exec};
pub use crate::terminal::screen::screen;
pub use crate::terminal::tty::tty;

pub use crate::command::arguments::args;
pub use crate::command::cmd::cmds;
pub use crate::command::cmd::{cmd, cmd_retval};
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_complete_pending, cmdq_defer_completion};
pub use crate::format::format_tree;
pub use crate::mux::session::session;
pub use crate::mux::window::window_pane_offset;
pub use crate::mux::window::{window_pane, winlink};
pub use crate::process::proc::tmuxpeer;
pub use crate::terminal::input::input_request;
pub use crate::terminal::tty_term::tty_code;

pub use crate::command::arguments::args_parse;
pub use crate::command::cmd::cmd_entry;
pub use crate::command::cmd::{cmd_entry_flag, cmd_find_type};

use std::os::fd::{FromRawFd, OwnedFd};

use crate::app::driver::IoContext;
use crate::app::endpoint::{EndpointHandle, NativeEndpoint};
use crate::mux::model::PaneKey;
use crate::mux::window::{
    window_pane_pipe_endpoint, window_pane_request_pipe_close, window_pane_request_pipe_command,
    window_pane_write,
};
use crate::process::job_driver::{JobDriverEvent, JobTerminalCause};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;

unsafe extern "C" {
    unsafe fn format_create(
        _: *mut client,
        _: *mut cmdq_item,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> *mut format_tree;
    unsafe fn format_free(_: *mut format_tree);
    unsafe fn format_expand_time(
        _: *mut format_tree,
        _: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn format_defaults(
        _: *mut format_tree,
        _: *mut client,
        _: *mut session,
        _: *mut winlink,
        _: *mut window_pane,
    );
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmdq_get_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_get_target_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_get_target(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn window_pane_exited(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::platform::libc_bindings::{
    __socket_type, AF_UNIX, PF_UNSPEC, SIG_BLOCK, SIG_SETMASK, pid_t, sigset_t, timeval, u_char,
    u_int, u_short,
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
    pub entry: C2Rust_Unnamed_11,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_11 {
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
    pub c2rust_unnamed: C2Rust_Unnamed_12,
    pub flags: u_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_12 {
    pub offset: u_int,
    pub data: C2Rust_Unnamed_13,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_13 {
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
    pub entry: C2Rust_Unnamed_22,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_22 {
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
    pub entry: C2Rust_Unnamed_28,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_28 {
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
    pub entry: C2Rust_Unnamed_29,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_29 {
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
    pub entry: C2Rust_Unnamed_30,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_30 {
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
    pub entry: C2Rust_Unnamed_31,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_31 {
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
    pub entry: C2Rust_Unnamed_32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_32 {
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
pub struct C2Rust_Unnamed_33(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_33 {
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
    pub entry: C2Rust_Unnamed_34,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_34 {
    pub le_next: *mut tty_term,
    pub le_prev: *mut *mut tty_term,
}
pub const EV_READ: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const EV_WRITE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_pipe_pane_entry: cmd_entry = cmd_entry {
    name: b"pipe-pane\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"pipep\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"IOot:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-IOo] [-t target-pane] [shell-command]\0".as_ptr() as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_pipe_pane_exec
            as unsafe extern "C" fn(
                *mut cmd,
                *mut cmdq_item,
                &mut crate::app::driver::IoContext<'_>,
            ) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_pipe_pane_exec(
    self_0: *mut cmd,
    item: *mut cmdq_item,
    io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let args = cmd_get_args(self_0);
    let target = cmdq_get_target(item);
    let tc = cmdq_get_target_client(item);
    let wp = (*target).wp;
    let s = (*target).s;
    let wl = (*target).wl;
    if window_pane_exited(wp) != 0 {
        cmdq_error(
            item,
            b"target pane has exited\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return cmd_retval::CMD_RETURN_ERROR;
    }

    let old_fd = (*wp).pipe_fd;
    let empty_command = args_count(args) == 0 as u_int
        || *args_string(args, 0 as u_int) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int;
    let close_only =
        empty_command || (args_has(args, 'o' as u_char) != 0 && old_fd != -1 as ::core::ffi::c_int);
    if close_only && old_fd == -1 as ::core::ffi::c_int {
        return cmd_retval::CMD_RETURN_NORMAL;
    }

    let (r#in, out) = if args_has(args, 'I' as u_char) != 0 {
        (true, args_has(args, 'O' as u_char) != 0)
    } else {
        (false, true)
    };
    let command = if close_only {
        None
    } else {
        let ft = format_create(
            cmdq_get_client(item),
            item,
            FORMAT_NONE,
            0 as ::core::ffi::c_int,
        );
        format_defaults(ft, tc, s, wl, wp);
        let formatted = format_expand_time(ft, args_string(args, 0 as u_int));
        format_free(ft);
        let command = CStr::from_ptr(formatted).to_owned();
        free(formatted.cast());
        Some(command)
    };
    let request = prepare_pipe_pane_request(item, wp, command, out, r#in);

    if old_fd != -1 as ::core::ffi::c_int {
        if !cmdq_defer_completion(item) {
            cmdq_error(
                item,
                b"pipe-pane failed: command completion unavailable\0".as_ptr()
                    as *const ::core::ffi::c_char,
            );
            return cmd_retval::CMD_RETURN_ERROR;
        }
        let _ = window_pane_request_pipe_command(wp, request);
        return cmd_retval::CMD_RETURN_WAIT;
    }

    commit_pipe_pane_request_now(request, wp, io)
}

pub(crate) struct OwnedPipePaneRequest {
    item: *mut cmdq_item,
    pane: PaneKey,
    command: Option<CString>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
}

unsafe fn prepare_pipe_pane_request(
    item: *mut cmdq_item,
    wp: *mut window_pane,
    command: Option<CString>,
    pipe_to_stdin: bool,
    pipe_from_stdout: bool,
) -> OwnedPipePaneRequest {
    OwnedPipePaneRequest {
        item,
        pane: (*wp).key.expect("registered pipe-pane must have a key"),
        command,
        pipe_to_stdin,
        pipe_from_stdout,
    }
}

unsafe fn run_pipe_pane_request(
    request: &OwnedPipePaneRequest,
    wp: *mut window_pane,
    io: &mut IoContext<'_>,
) -> cmd_retval {
    if (*wp).key != Some(request.pane) {
        cmdq_error(
            request.item,
            b"pipe-pane failed: target no longer exists\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return cmd_retval::CMD_RETURN_ERROR;
    }
    let Some(command) = request.command.as_ref() else {
        return cmd_retval::CMD_RETURN_NORMAL;
    };

    let mut pipe_fd: [::core::ffi::c_int; 2] = [0; 2];
    #[cfg(feature = "usdt-probes")]
    crate::runtime::trace::probes::spawn__start!(|| crate::runtime::trace::SPAWN_PIPE_PANE);
    if socketpair(
        AF_UNIX,
        __socket_type::SOCK_STREAM.0 as ::core::ffi::c_int,
        PF_UNSPEC,
        &raw mut pipe_fd as *mut ::core::ffi::c_int,
    ) != 0 as ::core::ffi::c_int
    {
        let spawn_error = *__errno_location();
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::spawn__parent!(|| (
            crate::runtime::trace::SPAWN_PIPE_PANE,
            -1,
            spawn_error,
        ));
        cmdq_error(
            request.item,
            b"socketpair error: %s\0".as_ptr() as *const ::core::ffi::c_char,
            strerror(spawn_error),
        );
        return cmd_retval::CMD_RETURN_ERROR;
    }
    let mut exec_argv = [
        c"sh".as_ptr().cast_mut(),
        c"-c".as_ptr().cast_mut(),
        command.as_ptr().cast_mut(),
    ];
    let prepared_argv = PreparedArgv::prepare(
        exec_argv.len() as ::core::ffi::c_int,
        exec_argv.as_mut_ptr(),
    )
    .ok();
    let argv_view = prepared_argv
        .as_ref()
        .map(PreparedArgv::child_view)
        .unwrap_or_else(crate::process::ChildArgv::failed);
    let environment_view = ChildEnvp::borrowed(libc_environ);
    let shell_fallback = CStr::from_ptr(_PATH_BSHELL.as_ptr());
    let prepared_path = PreparedExec::prepare_path_for(shell_fallback, environment_view).ok();
    let prepared_exec = prepared_path.as_ref().and_then(|path| {
        PreparedExec::prepare(argv_view, environment_view, path, shell_fallback).ok()
    });
    let mut set = sigset_t { __val: [0; 16] };
    let mut oldset = sigset_t { __val: [0; 16] };
    sigfillset(&raw mut set);
    sigprocmask(SIG_BLOCK, &raw mut set, &raw mut oldset);
    let spawn_data = PipePaneSpawnData::prepare(
        prepared_exec
            .as_ref()
            .map(ChildExec::borrowed)
            .unwrap_or_else(ChildExec::failed),
        oldset,
        pipe_fd,
        request.pipe_to_stdin,
        request.pipe_from_stdout,
    );
    (*wp).pipe_pid = fork() as pid_t;
    match (*wp).pipe_pid {
        -1 => {
            let spawn_error = *__errno_location();
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PIPE_PANE,
                -1,
                spawn_error,
            ));
            sigprocmask(
                SIG_SETMASK,
                &raw mut oldset,
                ::core::ptr::null_mut::<sigset_t>(),
            );
            cmdq_error(
                request.item,
                b"fork error: %s\0".as_ptr() as *const ::core::ffi::c_char,
                strerror(spawn_error),
            );
            close(pipe_fd[0usize]);
            close(pipe_fd[1usize]);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        0 => pipe_pane_child_exec(&spawn_data),
        _ => {
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PIPE_PANE,
                (*wp).pipe_pid,
                0,
            ));
            sigprocmask(
                SIG_SETMASK,
                &raw mut oldset,
                ::core::ptr::null_mut::<sigset_t>(),
            );
            close(pipe_fd[1usize]);
            (*wp).pipe_fd = pipe_fd[0usize];
            let wpo = &raw mut (*wp).pipe_offset;
            memcpy(
                wpo as *mut ::core::ffi::c_void,
                &raw mut (*wp).offset as *const ::core::ffi::c_void,
                ::core::mem::size_of::<window_pane_offset>(),
            );
            // `-O` enables writing pane output to the pipe, `-I` reading the
            // pipe into the pane (upstream EV_WRITE / EV_READ enables).
            (*wp).pipe_endpoint = EndpointHandle::new(NativeEndpoint::create(
                OwnedFd::from_raw_fd((*wp).pipe_fd),
                ModelLink::Pane((*wp).id),
                request.pipe_from_stdout,
                request.pipe_to_stdin,
            ));
            window_pane_pipe_endpoint(wp)
                .expect("new pipe endpoint must be owner-visible")
                .open(io);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    };
}

pub(crate) unsafe fn commit_pipe_pane_request_now(
    request: OwnedPipePaneRequest,
    wp: *mut window_pane,
    io: &mut IoContext<'_>,
) -> cmd_retval {
    run_pipe_pane_request(&request, wp, io)
}

pub(crate) unsafe fn commit_pipe_pane_request(
    request: OwnedPipePaneRequest,
    wp: *mut window_pane,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    let retval = run_pipe_pane_request(&request, wp, io);
    drop(request);
    cmdq_complete_pending(item, retval, io)
}

pub(crate) unsafe fn complete_pipe_pane_request(
    request: OwnedPipePaneRequest,
    retval: cmd_retval,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    drop(request);
    cmdq_complete_pending(item, retval, io)
}

pub(crate) unsafe fn cancel_pipe_pane_request(
    request: OwnedPipePaneRequest,
    io: &mut IoContext<'_>,
) -> bool {
    cmdq_error(
        request.item,
        b"pipe-pane failed: target no longer exists\0".as_ptr() as *const ::core::ffi::c_char,
    );
    complete_pipe_pane_request(request, cmd_retval::CMD_RETURN_ERROR, io)
}

pub(crate) unsafe fn fail_pipe_pane_close(
    request: OwnedPipePaneRequest,
    io: &mut IoContext<'_>,
) -> bool {
    cmdq_error(
        request.item,
        b"pipe-pane failed: endpoint close failed\0".as_ptr() as *const ::core::ffi::c_char,
    );
    complete_pipe_pane_request(request, cmd_retval::CMD_RETURN_ERROR, io)
}
/// Route an endpoint task event to the pane whose pipe-pane owns `source`.
/// Mirrors the upstream read/write/error bufferevent callbacks.
pub(crate) unsafe fn pipe_pane_endpoint_event(
    io: &mut IoContext<'_>,
    source: ResourceEpoch,
    event: &JobDriverEvent,
) -> bool {
    let model = io.model_handle();
    let panes = model.with_registry(|registry| registry.pane_pointers());
    for wp in panes {
        let Some(pipe) = window_pane_pipe_endpoint(wp).filter(|pipe| pipe.is_source(source)) else {
            continue;
        };
        pipe.observe(event);
        match event {
            JobDriverEvent::Output { .. } => {
                let bytes = std::mem::take(&mut pipe.ingress);
                log_debug(
                    b"%%%u pipe read %zu\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id.get(),
                    bytes.len(),
                );
                window_pane_write(wp, &bytes);
            }
            JobDriverEvent::WriteProgress { .. } => {
                if pipe.pending_write_bytes() == 0 {
                    log_debug(
                        b"%%%u pipe empty\0".as_ptr() as *const ::core::ffi::c_char,
                        (*wp).id.get(),
                    );
                }
            }
            JobDriverEvent::Terminal { cause, .. } => {
                if *cause != JobTerminalCause::Cancelled {
                    log_debug(
                        b"%%%u pipe error\0".as_ptr() as *const ::core::ffi::c_char,
                        (*wp).id.get(),
                    );
                    let _ = window_pane_request_pipe_close(wp);
                }
            }
        }
        return true;
    }
    false
}
