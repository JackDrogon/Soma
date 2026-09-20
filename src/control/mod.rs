pub mod notify;

use crate::app::server_client::clients;
use crate::app::server_client::server_client_control_closed;
pub use crate::app::server_client::{client, key_event, mouse_event};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::platform::libc_bindings::{
    __errno_location, close, free, memcpy, memset, poll, strcmp, strlen,
};
pub use crate::terminal::screen::screen;
pub use crate::terminal::tty::tty;
use std::collections::BTreeMap;
use std::ops::Bound;

pub use crate::command::arguments::args;
pub use crate::command::cmd::{cmd_retval, cmds};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::format_tree;
use crate::mux::PaneId;
pub use crate::mux::session::session;
use crate::mux::window::window_pane_find_by_id;
pub use crate::mux::window::{window, window_pane, winlink, winlinks};
pub use crate::process::proc::tmuxpeer;
pub use crate::terminal::input::input_request;
pub use crate::terminal::tty_term::tty_code;

pub use crate::command::cmd_queue::cmdq_state;
pub use crate::events::monitor::{monitor_set, monitor_type};

use std::fs::File;
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use crate::app::driver::{CoreStep, IoContext};
use crate::app::endpoint::{
    EndpointCloseError, EndpointHandle, NativeEndpoint, begin_close_set, poll_close_set,
};
use crate::process::job_driver::{JobDriverEvent, JobTerminalCause};
use crate::runtime::fd::{FdClass, classify};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;

unsafe extern "C" {
    #[link_name = "soma_evbuffer_new"]
    unsafe fn evbuffer_new() -> *mut evbuffer;
    #[link_name = "soma_evbuffer_free"]
    unsafe fn evbuffer_free(buf: *mut evbuffer);
    #[link_name = "soma_evbuffer_get_length"]
    unsafe fn evbuffer_get_length(buf: *const evbuffer) -> size_t;
    #[link_name = "soma_evbuffer_add"]
    unsafe fn evbuffer_add(
        buf: *mut evbuffer,
        data: *const ::core::ffi::c_void,
        datlen: size_t,
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_evbuffer_readln"]
    unsafe fn evbuffer_readln(
        buffer: *mut evbuffer,
        n_read_out: *mut size_t,
        eol_style: evbuffer_eol_style,
    ) -> *mut ::core::ffi::c_char;
    #[link_name = "soma_evbuffer_add_printf"]
    unsafe fn evbuffer_add_printf(
        buf: *mut evbuffer,
        fmt: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_evbuffer_read"]
    unsafe fn evbuffer_read(
        buffer: *mut evbuffer,
        fd: ::core::ffi::c_int,
        howmuch: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_evbuffer_pullup"]
    unsafe fn evbuffer_pullup(buf: *mut evbuffer, size: ssize_t) -> *mut ::core::ffi::c_uchar;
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
    unsafe fn get_timer() -> uint64_t;
    unsafe fn cmd_parse_and_append(
        _: *const ::core::ffi::c_char,
        _: *mut cmd_parse_input,
        _: *mut client,
        _: *mut cmdq_state,
        _: *mut *mut ::core::ffi::c_char,
    ) -> cmd_parse_status;
    unsafe fn cmdq_new_state(
        _: *mut cmd_find_state,
        _: *mut key_event,
        _: ::core::ffi::c_int,
    ) -> *mut cmdq_state;
    unsafe fn cmdq_free_state(_: *mut cmdq_state);
    unsafe fn cmdq_get_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_append(_: *mut client, _: *mut cmdq_item) -> *mut cmdq_item;
    unsafe fn cmdq_guard(_: *mut cmdq_item, _: *const ::core::ffi::c_char, _: ::core::ffi::c_int);
    unsafe fn winlink_find_by_window(_: *mut winlinks, _: *mut window) -> *mut winlink;
    unsafe fn window_pane_get_new_data(
        _: *mut window_pane,
        _: *mut window_pane_offset,
        _: *mut size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn window_pane_update_used_data(
        _: *mut window_pane,
        _: *mut window_pane_offset,
        _: size_t,
    );
    unsafe fn monitor_create_client(
        _: *mut client,
        _: monitor_cb,
        _: *mut ::core::ffi::c_void,
    ) -> *mut monitor_set;
    unsafe fn monitor_destroy(_: *mut monitor_set);
    unsafe fn monitor_add(
        _: *mut monitor_set,
        _: *const ::core::ffi::c_char,
        _: monitor_type,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    );
    unsafe fn monitor_remove(_: *mut monitor_set, _: *const ::core::ffi::c_char);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::platform::libc_bindings::{
    nfds_t, pollfd, size_t, ssize_t, timeval, u_char, u_int, u_short, uint64_t,
};
pub use crate::runtime::{bufferevent, evbuffer, evbuffer_eol_style, event};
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
#[derive(Copy, Clone)]
#[repr(C)]
pub struct control_state {
    pub panes: control_panes,
    pub windows: control_windows,
    pub pending_list: C2Rust_Unnamed_40,
    pub pending_count: u_int,
    pub all_blocks: C2Rust_Unnamed_37,
    pub queued_reply_bytes: size_t,
    // Native endpoints (WP7). With CLIENT_CONTROLCONTROL both handles are the
    // same endpoint. Encoding of pending pane output is demand driven: it runs
    // when output is queued while nothing is in flight, and on write progress.
    pub read_endpoint: EndpointHandle,
    pub write_endpoint: EndpointHandle,
    write_immediate: *mut ::core::ffi::c_void,
    pub encode_requested: ::core::ffi::c_int,
    read_ready: ::core::ffi::c_int,
    read_eof_pending: ::core::ffi::c_int,
    pub lifecycle: ::core::ffi::c_int,
    pub close_failure_reported: ::core::ffi::c_int,
    pub subs: *mut monitor_set,
    pub guard_depth: ::core::ffi::c_int,
    pub deferred: C2Rust_Unnamed_35,
}

struct ImmediateControlOutput {
    file: File,
    failed: bool,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub tqh_first: *mut control_line,
    pub tqh_last: *mut *mut control_line,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct control_line {
    pub line: *mut ::core::ffi::c_char,
    pub entry: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub tqe_next: *mut control_line,
    pub tqe_prev: *mut *mut control_line,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub tqh_first: *mut control_block,
    pub tqh_last: *mut *mut control_block,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct control_block {
    pub size: size_t,
    pub line: *mut ::core::ffi::c_char,
    pub t: uint64_t,
    pub entry: C2Rust_Unnamed_39,
    pub all_entry: C2Rust_Unnamed_38,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_38 {
    pub tqe_next: *mut control_block,
    pub tqe_prev: *mut *mut control_block,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_39 {
    pub tqe_next: *mut control_block,
    pub tqe_prev: *mut *mut control_block,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_40 {
    pub tqh_first: *mut control_pane,
    pub tqh_last: *mut *mut control_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct control_pane {
    pub pane: u_int,
    pub offset: window_pane_offset,
    pub queued: window_pane_offset,
    pub flags: ::core::ffi::c_int,
    pub pending_flag: ::core::ffi::c_int,
    pub pending_entry: C2Rust_Unnamed_43,
    pub blocks: C2Rust_Unnamed_42,
    pub entry: C2Rust_Unnamed_41,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_41 {
    pub rbe_left: *mut control_pane,
    pub rbe_right: *mut control_pane,
    pub rbe_parent: *mut control_pane,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_42 {
    pub tqh_first: *mut control_block,
    pub tqh_last: *mut *mut control_block,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_43 {
    pub tqe_next: *mut control_pane,
    pub tqe_prev: *mut *mut control_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct control_windows {
    pub rbh_root: *mut control_window,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct control_window {
    pub window: u_int,
    pub sx: u_int,
    pub sy: u_int,
    pub entry: C2Rust_Unnamed_44,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_44 {
    pub rbe_left: *mut control_window,
    pub rbe_right: *mut control_window,
    pub rbe_parent: *mut control_window,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct control_panes {
    pub rbh_root: *mut control_pane,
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
pub struct cmd_parse_input {
    pub flags: ::core::ffi::c_int,
    pub file: *const ::core::ffi::c_char,
    pub line: u_int,
    pub item: *mut cmdq_item,
    pub c: *mut client,
    pub fs: cmd_find_state,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct monitor_change {
    pub name: *const ::core::ffi::c_char,
    pub value: *const ::core::ffi::c_char,
    pub last: *const ::core::ffi::c_char,
    pub c: *mut client,
    pub s: *mut session,
    pub wl: *mut winlink,
    pub wp: *mut window_pane,
}
pub type monitor_cb =
    Option<unsafe extern "C" fn(*mut monitor_change, *mut ::core::ffi::c_void) -> ()>;
pub use crate::platform::libc_bindings::{EAGAIN, EINTR, INFTIM, POLLIN, SIZE_MAX};
pub const EV_READ: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const EV_WRITE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub use crate::platform::libc_bindings::NULL;
pub const RB_BLACK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const RB_RED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const CMDQ_STATE_CONTROL: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_CONTROLCONTROL: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL_NOOUTPUT: ::core::ffi::c_int = 0x4000000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL_PAUSEAFTER: ::core::ffi::c_ulonglong =
    0x100000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_CONTROL_DISCARD: ::core::ffi::c_ulonglong =
    0x1000000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_UNATTACHEDFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const MONITOR_NOTIFY_INITIAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CONTROL_PANE_OFF: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CONTROL_PANE_PAUSED: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CONTROL_BUFFER_LOW: ::core::ffi::c_int = 512 as ::core::ffi::c_int;
pub const CONTROL_BUFFER_HIGH: ::core::ffi::c_int = 8192 as ::core::ffi::c_int;
pub const CONTROL_WRITE_MINIMUM: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
pub const CONTROL_MAXIMUM_AGE: ::core::ffi::c_int = 300000 as ::core::ffi::c_int;
pub const CONTROL_MAXIMUM_REPLY_BUFFER: ::core::ffi::c_int =
    64 as ::core::ffi::c_int * 1024 as ::core::ffi::c_int * 1024 as ::core::ffi::c_int;
pub const CONTROL_IGNORE_FLAGS: ::core::ffi::c_int =
    CLIENT_CONTROL_NOOUTPUT | CLIENT_UNATTACHEDFLAGS;

static mut CONTROL_PANE_TREES: BTreeMap<usize, BTreeMap<u_int, *mut control_pane>> =
    BTreeMap::new();
static mut CONTROL_PANE_OWNER: BTreeMap<usize, usize> = BTreeMap::new();
static mut CONTROL_WINDOW_TREES: BTreeMap<usize, BTreeMap<u_int, *mut control_window>> =
    BTreeMap::new();
static mut CONTROL_WINDOW_OWNER: BTreeMap<usize, usize> = BTreeMap::new();

unsafe extern "C" fn control_panes_RB_MINMAX(
    mut head: *mut control_panes,
    mut val: ::core::ffi::c_int,
) -> *mut control_pane {
    let Some(tree) = (*(&raw mut CONTROL_PANE_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_panes_RB_REMOVE(
    mut head: *mut control_panes,
    mut elm: *mut control_pane,
) -> *mut control_pane {
    (*(&raw mut CONTROL_PANE_OWNER)).remove(&(elm as usize));
    let trees = &raw mut CONTROL_PANE_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&(*elm).pane);
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn control_panes_RB_FIND(
    mut head: *mut control_panes,
    mut elm: *mut control_pane,
) -> *mut control_pane {
    return (*(&raw mut CONTROL_PANE_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&(*elm).pane))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_panes_RB_INSERT(
    mut head: *mut control_panes,
    mut elm: *mut control_pane,
) -> *mut control_pane {
    let tree = (*(&raw mut CONTROL_PANE_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry((*elm).pane) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut CONTROL_PANE_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<control_pane>();
}
unsafe extern "C" fn control_panes_RB_NEXT(mut elm: *mut control_pane) -> *mut control_pane {
    let Some(head) = (*(&raw mut CONTROL_PANE_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut CONTROL_PANE_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded((*elm).pane), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_windows_RB_FIND(
    mut head: *mut control_windows,
    mut elm: *mut control_window,
) -> *mut control_window {
    return (*(&raw mut CONTROL_WINDOW_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&(*elm).window))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_windows_RB_MINMAX(
    mut head: *mut control_windows,
    mut val: ::core::ffi::c_int,
) -> *mut control_window {
    let Some(tree) = (*(&raw mut CONTROL_WINDOW_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_windows_RB_REMOVE(
    mut head: *mut control_windows,
    mut elm: *mut control_window,
) -> *mut control_window {
    (*(&raw mut CONTROL_WINDOW_OWNER)).remove(&(elm as usize));
    let trees = &raw mut CONTROL_WINDOW_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&(*elm).window);
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn control_windows_RB_NEXT(mut elm: *mut control_window) -> *mut control_window {
    let Some(head) = (*(&raw mut CONTROL_WINDOW_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut CONTROL_WINDOW_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded((*elm).window), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_windows_RB_INSERT(
    mut head: *mut control_windows,
    mut elm: *mut control_window,
) -> *mut control_window {
    let tree = (*(&raw mut CONTROL_WINDOW_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry((*elm).window) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut CONTROL_WINDOW_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<control_window>();
}
unsafe extern "C" fn control_free_block(mut cs: *mut control_state, mut cb: *mut control_block) {
    let mut size: size_t = 0;
    if (*cb).size == 0 as size_t && !(*cb).line.is_null() {
        size = strlen((*cb).line).wrapping_add(1 as size_t);
        if (*cs).queued_reply_bytes > size {
            (*cs).queued_reply_bytes = (*cs).queued_reply_bytes.wrapping_sub(size);
        } else {
            (*cs).queued_reply_bytes = 0 as size_t;
        }
    }
    free((*cb).line as *mut ::core::ffi::c_void);
    if !(*cb).all_entry.tqe_next.is_null() {
        (*(*cb).all_entry.tqe_next).all_entry.tqe_prev = (*cb).all_entry.tqe_prev;
    } else {
        (*cs).all_blocks.tqh_last = (*cb).all_entry.tqe_prev;
    }
    *(*cb).all_entry.tqe_prev = (*cb).all_entry.tqe_next;
    free(cb as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn control_get_pane(
    mut c: *mut client,
    mut wp: *mut window_pane,
) -> *mut control_pane {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: control_pane = control_pane {
        pane: (*wp).id.get(),
        offset: window_pane_offset { used: 0 },
        queued: window_pane_offset { used: 0 },
        flags: 0,
        pending_flag: 0,
        pending_entry: C2Rust_Unnamed_43 {
            tqe_next: ::core::ptr::null_mut::<control_pane>(),
            tqe_prev: ::core::ptr::null_mut::<*mut control_pane>(),
        },
        blocks: C2Rust_Unnamed_42 {
            tqh_first: ::core::ptr::null_mut::<control_block>(),
            tqh_last: ::core::ptr::null_mut::<*mut control_block>(),
        },
        entry: C2Rust_Unnamed_41 {
            rbe_left: ::core::ptr::null_mut::<control_pane>(),
            rbe_right: ::core::ptr::null_mut::<control_pane>(),
            rbe_parent: ::core::ptr::null_mut::<control_pane>(),
            rbe_color: 0,
        },
    };
    return control_panes_RB_FIND(&raw mut (*cs).panes, &raw mut cp);
}
unsafe extern "C" fn control_add_pane(
    mut c: *mut client,
    mut wp: *mut window_pane,
) -> *mut control_pane {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_get_pane(c, wp);
    if !cp.is_null() {
        return cp;
    }
    cp = xcalloc(1 as size_t, ::core::mem::size_of::<control_pane>()) as *mut control_pane;
    (*cp).pane = (*wp).id.get();
    control_panes_RB_INSERT(&raw mut (*cs).panes, cp);
    memcpy(
        &raw mut (*cp).offset as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
    memcpy(
        &raw mut (*cp).queued as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
    (*cp).blocks.tqh_first = ::core::ptr::null_mut::<control_block>();
    (*cp).blocks.tqh_last = &raw mut (*cp).blocks.tqh_first;
    return cp;
}
unsafe extern "C" fn control_get_window(
    mut c: *mut client,
    mut window: u_int,
) -> *mut control_window {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cw: control_window = control_window {
        window: window,
        sx: 0,
        sy: 0,
        entry: C2Rust_Unnamed_44 {
            rbe_left: ::core::ptr::null_mut::<control_window>(),
            rbe_right: ::core::ptr::null_mut::<control_window>(),
            rbe_parent: ::core::ptr::null_mut::<control_window>(),
            rbe_color: 0,
        },
    };
    if cs.is_null() {
        return ::core::ptr::null_mut::<control_window>();
    }
    return control_windows_RB_FIND(&raw mut (*cs).windows, &raw mut cw);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_set_window_size(
    mut c: *mut client,
    mut window: u_int,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cw: *mut control_window = ::core::ptr::null_mut::<control_window>();
    if cs.is_null() {
        return;
    }
    cw = control_get_window(c, window);
    if cw.is_null() {
        cw = xcalloc(1 as size_t, ::core::mem::size_of::<control_window>()) as *mut control_window;
        (*cw).window = window;
        control_windows_RB_INSERT(&raw mut (*cs).windows, cw);
    }
    (*cw).sx = sx;
    (*cw).sy = sy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_get_window_size(
    mut c: *mut client,
    mut window: u_int,
    mut sx: *mut u_int,
    mut sy: *mut u_int,
) -> ::core::ffi::c_int {
    let mut cw: *mut control_window = ::core::ptr::null_mut::<control_window>();
    cw = control_get_window(c, window);
    if cw.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    *sx = (*cw).sx;
    *sy = (*cw).sy;
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_clear_window_size(mut c: *mut client, mut window: u_int) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cw: *mut control_window = ::core::ptr::null_mut::<control_window>();
    if cs.is_null() {
        return;
    }
    cw = control_get_window(c, window);
    if !cw.is_null() {
        control_windows_RB_REMOVE(&raw mut (*cs).windows, cw);
        free(cw as *mut ::core::ffi::c_void);
    }
}
unsafe extern "C" fn control_discard_pane(mut c: *mut client, mut cp: *mut control_pane) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cb1: *mut control_block = ::core::ptr::null_mut::<control_block>();
    cb = (*cp).blocks.tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if !(*cb).entry.tqe_next.is_null() {
            (*(*cb).entry.tqe_next).entry.tqe_prev = (*cb).entry.tqe_prev;
        } else {
            (*cp).blocks.tqh_last = (*cb).entry.tqe_prev;
        }
        *(*cb).entry.tqe_prev = (*cb).entry.tqe_next;
        control_free_block(cs, cb);
        cb = cb1;
    }
}
unsafe extern "C" fn control_window_pane(mut c: *mut client, mut pane: u_int) -> *mut window_pane {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if (*c).session.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    wp = window_pane_find_by_id(PaneId::new(pane));
    if wp.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    if winlink_find_by_window(&raw mut (*(*c).session).windows, (*wp).window).is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_reset_offsets(mut c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    let mut cp1: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_panes_RB_MINMAX(&raw mut (*cs).panes, RB_NEGINF);
    while !cp.is_null() && {
        cp1 = control_panes_RB_NEXT(cp);
        1 as ::core::ffi::c_int != 0
    } {
        control_discard_pane(c, cp);
        control_panes_RB_REMOVE(&raw mut (*cs).panes, cp);
        free(cp as *mut ::core::ffi::c_void);
        cp = cp1;
    }
    (*cs).pending_list.tqh_first = ::core::ptr::null_mut::<control_pane>();
    (*cs).pending_list.tqh_last = &raw mut (*cs).pending_list.tqh_first;
    (*cs).pending_count = 0 as u_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_pane_offset(
    mut c: *mut client,
    mut wp: *mut window_pane,
    mut off: *mut ::core::ffi::c_int,
) -> *mut window_pane_offset {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    #[cfg(soma_internal_resource_probe)]
    let probe_queue = control_write_queue(cs);
    if (*c).flags & CLIENT_CONTROL_NOOUTPUT as uint64_t != 0 {
        *off = 0 as ::core::ffi::c_int;
        #[cfg(soma_internal_resource_probe)]
        crate::runtime::probe::observe_control_decision(
            (*wp).id.get(),
            (*c).pid,
            probe_queue,
            false,
            crate::runtime::probe::ControlDecisionReason::NoOutput,
        );
        return ::core::ptr::null_mut::<window_pane_offset>();
    }
    cp = control_get_pane(c, wp);
    if cp.is_null() || (*cp).flags & CONTROL_PANE_PAUSED != 0 {
        *off = 0 as ::core::ffi::c_int;
        #[cfg(soma_internal_resource_probe)]
        crate::runtime::probe::observe_control_decision(
            (*wp).id.get(),
            (*c).pid,
            probe_queue,
            false,
            if cp.is_null() {
                crate::runtime::probe::ControlDecisionReason::MissingPane
            } else {
                crate::runtime::probe::ControlDecisionReason::Paused
            },
        );
        return ::core::ptr::null_mut::<window_pane_offset>();
    }
    if (*cp).flags & CONTROL_PANE_OFF != 0 {
        *off = 1 as ::core::ffi::c_int;
        #[cfg(soma_internal_resource_probe)]
        crate::runtime::probe::observe_control_decision(
            (*wp).id.get(),
            (*c).pid,
            probe_queue,
            true,
            crate::runtime::probe::ControlDecisionReason::PaneOff,
        );
        return ::core::ptr::null_mut::<window_pane_offset>();
    }
    *off = (control_write_queue(cs) >= CONTROL_BUFFER_LOW as size_t) as ::core::ffi::c_int;
    #[cfg(soma_internal_resource_probe)]
    crate::runtime::probe::observe_control_decision(
        (*wp).id.get(),
        (*c).pid,
        probe_queue,
        *off != 0,
        if *off != 0 {
            crate::runtime::probe::ControlDecisionReason::QueueThreshold
        } else {
            crate::runtime::probe::ControlDecisionReason::QueueBelowThreshold
        },
    );
    return &raw mut (*cp).offset;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_set_pane_on(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_get_pane(c, wp);
    if !cp.is_null() && (*cp).flags & CONTROL_PANE_OFF != 0 {
        (*cp).flags &= !CONTROL_PANE_OFF;
        memcpy(
            &raw mut (*cp).offset as *mut ::core::ffi::c_void,
            &raw mut (*wp).offset as *const ::core::ffi::c_void,
            ::core::mem::size_of::<window_pane_offset>(),
        );
        memcpy(
            &raw mut (*cp).queued as *mut ::core::ffi::c_void,
            &raw mut (*wp).offset as *const ::core::ffi::c_void,
            ::core::mem::size_of::<window_pane_offset>(),
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_set_pane_off(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_add_pane(c, wp);
    control_discard_pane(c, cp);
    memcpy(
        &raw mut (*cp).offset as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
    memcpy(
        &raw mut (*cp).queued as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
    (*cp).flags |= CONTROL_PANE_OFF;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_continue_pane(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_get_pane(c, wp);
    if !cp.is_null() && (*cp).flags & CONTROL_PANE_PAUSED != 0 {
        (*cp).flags &= !CONTROL_PANE_PAUSED;
        memcpy(
            &raw mut (*cp).offset as *mut ::core::ffi::c_void,
            &raw mut (*wp).offset as *const ::core::ffi::c_void,
            ::core::mem::size_of::<window_pane_offset>(),
        );
        memcpy(
            &raw mut (*cp).queued as *mut ::core::ffi::c_void,
            &raw mut (*wp).offset as *const ::core::ffi::c_void,
            ::core::mem::size_of::<window_pane_offset>(),
        );
        control_notify_write(
            c,
            b"%%continue %%%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp).id.get(),
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_pause_pane(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_add_pane(c, wp);
    if !(*cp).flags & CONTROL_PANE_PAUSED != 0 {
        (*cp).flags |= CONTROL_PANE_PAUSED;
        control_discard_pane(c, cp);
        control_notify_write(
            c,
            b"%%pause %%%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp).id.get(),
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_reset_pane(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    if (*c).control_state.is_null() {
        return;
    }
    cp = control_get_pane(c, wp);
    if cp.is_null() {
        return;
    }
    control_discard_pane(c, cp);
    memcpy(
        &raw mut (*cp).offset as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
    memcpy(
        &raw mut (*cp).queued as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
}
unsafe extern "C" fn control_check_reply_buffer(
    mut c: *mut client,
    mut added: size_t,
) -> ::core::ffi::c_int {
    let mut cs: *mut control_state = (*c).control_state;
    let mut size: size_t = 0;
    if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_DISCARD != 0 {
        return 1 as ::core::ffi::c_int;
    }
    size = control_write_queue(cs);
    size = size.wrapping_add((*cs).queued_reply_bytes);
    size = size.wrapping_add(added);
    if size < CONTROL_MAXIMUM_REPLY_BUFFER as size_t {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: %s: %zu bytes of replies buffered\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_check_reply_buffer\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        size,
    );
    if !(*c).flags & CLIENT_EXIT as uint64_t != 0 {
        (*c).exit_message = xstrdup(b"too far behind\0".as_ptr() as *const ::core::ffi::c_char);
        (*c).flags |= CLIENT_EXIT as uint64_t;
        control_discard(c);
    }
    (*c).flags = ((*c).flags as ::core::ffi::c_ulonglong | CLIENT_CONTROL_DISCARD) as uint64_t;
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn control_write_line(mut c: *mut client, mut line: *mut ::core::ffi::c_char) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut size: size_t = strlen(line).wrapping_add(1 as size_t);
    #[cfg(soma_internal_resource_probe)]
    let probe_before = control_write_queue(cs);
    if control_check_reply_buffer(c, size) != 0 {
        free(line as *mut ::core::ffi::c_void);
        return;
    }
    if (*cs).all_blocks.tqh_first.is_null() {
        log_debug(
            b"%s: %s: writing line: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"control_write_line\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            line,
        );
        control_queue_raw(cs, line.cast(), size.wrapping_sub(1 as size_t));
        control_queue_bytes(cs, b"\n");
        #[cfg(soma_internal_resource_probe)]
        crate::runtime::probe::observe_control_queue(
            (*c).pid,
            "control_write_line",
            probe_before,
            control_write_queue(cs),
        );
        control_request_encode(c);
        free(line as *mut ::core::ffi::c_void);
        return;
    }
    cb = xcalloc(1 as size_t, ::core::mem::size_of::<control_block>()) as *mut control_block;
    (*cb).line = line;
    (*cb).all_entry.tqe_next = ::core::ptr::null_mut::<control_block>();
    (*cb).all_entry.tqe_prev = (*cs).all_blocks.tqh_last;
    *(*cs).all_blocks.tqh_last = cb;
    (*cs).all_blocks.tqh_last = &raw mut (*cb).all_entry.tqe_next;
    (*cs).queued_reply_bytes = (*cs).queued_reply_bytes.wrapping_add(size);
    (*cb).t = get_timer();
    #[cfg(soma_internal_resource_probe)]
    crate::runtime::probe::observe_control_queue(
        (*c).pid,
        "control_write_line",
        probe_before,
        control_write_queue(cs),
    );
    log_debug(
        b"%s: %s: storing line: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_write_line\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*cb).line,
    );
    control_request_encode(c);
}
unsafe extern "C" fn control_flush_deferred(mut c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cl: *mut control_line = ::core::ptr::null_mut::<control_line>();
    let mut cl1: *mut control_line = ::core::ptr::null_mut::<control_line>();
    cl = (*cs).deferred.tqh_first;
    while !cl.is_null() && {
        cl1 = (*cl).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if !(*cl).entry.tqe_next.is_null() {
            (*(*cl).entry.tqe_next).entry.tqe_prev = (*cl).entry.tqe_prev;
        } else {
            (*cs).deferred.tqh_last = (*cl).entry.tqe_prev;
        }
        *(*cl).entry.tqe_prev = (*cl).entry.tqe_next;
        control_write_line(c, (*cl).line);
        free(cl as *mut ::core::ffi::c_void);
        cl = cl1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_write(
    mut c: *mut client,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ap: ::core::ffi::VaList;
    if cs.is_null() {
        return;
    }
    ap = c2rust_args.clone();
    xvasprintf(&raw mut line, fmt, ap.clone());
    control_write_line(c, line);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_write_guard(
    mut c: *mut client,
    mut guard: *const ::core::ffi::c_char,
    mut t: ::core::ffi::c_long,
    mut number: u_int,
    mut flags: ::core::ffi::c_int,
) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if cs.is_null() {
        return;
    }
    if strcmp(guard, b"begin\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        (*cs).guard_depth += 1;
    }
    xasprintf(
        &raw mut line,
        b"%%%s %ld %u %d\0".as_ptr() as *const ::core::ffi::c_char,
        guard,
        t,
        number,
        flags,
    );
    control_write_line(c, line);
    if strcmp(guard, b"begin\0".as_ptr() as *const ::core::ffi::c_char) != 0 as ::core::ffi::c_int
        && (*cs).guard_depth > 0 as ::core::ffi::c_int
        && {
            (*cs).guard_depth -= 1;
            (*cs).guard_depth == 0 as ::core::ffi::c_int
        }
    {
        control_flush_deferred(c);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_notify_write(
    mut c: *mut client,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cl: *mut control_line = ::core::ptr::null_mut::<control_line>();
    let mut ap: ::core::ffi::VaList;
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if cs.is_null() {
        return;
    }
    ap = c2rust_args.clone();
    xvasprintf(&raw mut line, fmt, ap.clone());
    if (*cs).guard_depth == 0 as ::core::ffi::c_int {
        control_write_line(c, line);
        return;
    }
    log_debug(
        b"%s: %s: deferring notification: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_notify_write\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        line,
    );
    cl = xcalloc(1 as size_t, ::core::mem::size_of::<control_line>()) as *mut control_line;
    (*cl).line = line;
    (*cl).entry.tqe_next = ::core::ptr::null_mut::<control_line>();
    (*cl).entry.tqe_prev = (*cs).deferred.tqh_last;
    *(*cs).deferred.tqh_last = cl;
    (*cs).deferred.tqh_last = &raw mut (*cl).entry.tqe_next;
}
unsafe extern "C" fn control_check_age(
    mut c: *mut client,
    mut wp: *mut window_pane,
    mut cp: *mut control_pane,
) -> ::core::ffi::c_int {
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut t: uint64_t = 0;
    let mut age: uint64_t = 0;
    cb = (*cp).blocks.tqh_first;
    if cb.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    t = get_timer();
    if (*cb).t >= t {
        return 0 as ::core::ffi::c_int;
    }
    age = t.wrapping_sub((*cb).t);
    log_debug(
        b"%s: %s: %%%u is %llu behind\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_check_age\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*wp).id.get(),
        age as ::core::ffi::c_ulonglong,
    );
    if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_PAUSEAFTER != 0 {
        if age < (*c).pause_age as uint64_t {
            return 0 as ::core::ffi::c_int;
        }
        (*cp).flags |= CONTROL_PANE_PAUSED;
        control_discard_pane(c, cp);
        control_notify_write(
            c,
            b"%%pause %%%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp).id.get(),
        );
    } else {
        if age < CONTROL_MAXIMUM_AGE as uint64_t {
            return 0 as ::core::ffi::c_int;
        }
        (*c).exit_message = xstrdup(b"too far behind\0".as_ptr() as *const ::core::ffi::c_char);
        (*c).flags |= CLIENT_EXIT as uint64_t;
        control_discard(c);
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_write_output(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut new_size: size_t = 0;
    if winlink_find_by_window(&raw mut (*(*c).session).windows, (*wp).window).is_null() {
        return;
    }
    if (*c).flags & (CONTROL_IGNORE_FLAGS | CLIENT_EXIT) as uint64_t != 0 {
        cp = control_get_pane(c, wp);
        if cp.is_null() {
            return;
        }
    } else {
        cp = control_add_pane(c, wp);
        if (*cp).flags & (CONTROL_PANE_OFF | CONTROL_PANE_PAUSED) == 0 {
            if control_check_age(c, wp, cp) != 0 {
                return;
            }
            window_pane_get_new_data(wp, &raw mut (*cp).queued, &raw mut new_size);
            if new_size == 0 as size_t {
                return;
            }
            window_pane_update_used_data(wp, &raw mut (*cp).queued, new_size);
            cb =
                xcalloc(1 as size_t, ::core::mem::size_of::<control_block>()) as *mut control_block;
            (*cb).size = new_size;
            (*cb).all_entry.tqe_next = ::core::ptr::null_mut::<control_block>();
            (*cb).all_entry.tqe_prev = (*cs).all_blocks.tqh_last;
            *(*cs).all_blocks.tqh_last = cb;
            (*cs).all_blocks.tqh_last = &raw mut (*cb).all_entry.tqe_next;
            (*cb).t = get_timer();
            (*cb).entry.tqe_next = ::core::ptr::null_mut::<control_block>();
            (*cb).entry.tqe_prev = (*cp).blocks.tqh_last;
            *(*cp).blocks.tqh_last = cb;
            (*cp).blocks.tqh_last = &raw mut (*cb).entry.tqe_next;
            log_debug(
                b"%s: %s: new output block of %zu for %%%u\0".as_ptr()
                    as *const ::core::ffi::c_char,
                b"control_write_output\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
                (*cb).size,
                (*wp).id.get(),
            );
            if (*cp).pending_flag == 0 {
                log_debug(
                    b"%s: %s: %%%u now pending\0".as_ptr() as *const ::core::ffi::c_char,
                    b"control_write_output\0".as_ptr() as *const ::core::ffi::c_char,
                    (*c).name,
                    (*wp).id.get(),
                );
                (*cp).pending_entry.tqe_next = ::core::ptr::null_mut::<control_pane>();
                (*cp).pending_entry.tqe_prev = (*cs).pending_list.tqh_last;
                *(*cs).pending_list.tqh_last = cp;
                (*cs).pending_list.tqh_last = &raw mut (*cp).pending_entry.tqe_next;
                (*cp).pending_flag = 1 as ::core::ffi::c_int;
                (*cs).pending_count = (*cs).pending_count.wrapping_add(1);
            }
            control_request_encode(c);
            return;
        }
    }
    log_debug(
        b"%s: %s: ignoring pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_write_output\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*wp).id.get(),
    );
    window_pane_update_used_data(wp, &raw mut (*cp).offset, SIZE_MAX as size_t);
    window_pane_update_used_data(wp, &raw mut (*cp).queued, SIZE_MAX as size_t);
}
unsafe extern "C" fn control_error(
    mut item: *mut cmdq_item,
    mut data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut c: *mut client = cmdq_get_client(item);
    let mut error: *mut ::core::ffi::c_char = data as *mut ::core::ffi::c_char;
    cmdq_guard(
        item,
        b"begin\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    control_write(
        c,
        b"parse error: %s\0".as_ptr() as *const ::core::ffi::c_char,
        error,
    );
    cmdq_guard(
        item,
        b"error\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    free(error as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe fn control_write_queue(cs: *mut control_state) -> size_t {
    let endpoint = (*cs).write_endpoint.get();
    if endpoint.is_null() {
        0
    } else {
        (*endpoint).pending_write_bytes()
    }
}

unsafe fn control_queue_bytes(cs: *mut control_state, bytes: &[u8]) {
    let endpoint = (*cs).write_endpoint.get();
    if !endpoint.is_null() {
        (*endpoint).write(bytes);
        return;
    }
    let output = (*cs).write_immediate.cast::<ImmediateControlOutput>();
    if !output.is_null() {
        let result = (*output).file.write_all(bytes);
        if result.is_err() {
            (*output).failed = true;
        }
    }
}

unsafe fn control_create_write_target(
    fd: OwnedFd,
    model: ModelLink,
) -> (EndpointHandle, *mut ::core::ffi::c_void) {
    if matches!(classify(fd.as_raw_fd()), Ok(FdClass::Immediate(_))) {
        let output = Box::new(ImmediateControlOutput {
            file: File::from(fd),
            failed: false,
        });
        return (EndpointHandle::NULL, Box::into_raw(output).cast());
    }
    (
        EndpointHandle::new(NativeEndpoint::create(fd, model, false, true)),
        ::core::ptr::null_mut(),
    )
}

unsafe fn control_queue_raw(cs: *mut control_state, data: *const u8, len: size_t) {
    if len != 0 && !data.is_null() {
        control_queue_bytes(cs, ::core::slice::from_raw_parts(data, len));
    }
}

// Upstream enabled EV_WRITE and let the low-watermark write callback encode
// more; here encoding runs from the server loop when requested, and again once
// write progress has drained the endpoint to that watermark.
unsafe fn control_request_encode(c: *mut client) {
    let cs = (*c).control_state;
    if !cs.is_null() {
        (*cs).encode_requested = 1;
    }
}

const CONTROL_LIFECYCLE_OPEN_PENDING: ::core::ffi::c_int = 0;
const CONTROL_LIFECYCLE_ACTIVE: ::core::ffi::c_int = 1;
const CONTROL_LIFECYCLE_CLOSE_REQUESTED: ::core::ffi::c_int = 2;
const CONTROL_LIFECYCLE_CLOSING: ::core::ffi::c_int = 3;
const CONTROL_LIFECYCLE_CLOSE_UNOPENED: ::core::ffi::c_int = 4;

unsafe fn unique_control_endpoints(cs: *mut control_state) -> Vec<*mut NativeEndpoint> {
    let read = (*cs).read_endpoint.get();
    let write = (*cs).write_endpoint.get();
    let mut endpoints = Vec::with_capacity(2);
    if !read.is_null() {
        endpoints.push(read);
    }
    if !write.is_null() && write != read {
        endpoints.push(write);
    }
    endpoints
}

pub(crate) unsafe fn control_dispatch() {
    let mut c = clients.tqh_first;
    while !c.is_null() {
        let next = (*c).entry.tqe_next;
        let cs = (*c).control_state;
        if !cs.is_null()
            && !(*cs).write_immediate.is_null()
            && (*(*cs).write_immediate.cast::<ImmediateControlOutput>()).failed
        {
            (*c).flags |= CLIENT_EXIT as uint64_t;
        }
        if !cs.is_null() && (*cs).encode_requested != 0 {
            (*cs).encode_requested = 0;
            control_encode(c);
        }
        if !cs.is_null() && (*cs).read_eof_pending != 0 {
            (*cs).read_eof_pending = 0;
            (*c).flags |= CLIENT_EXIT as uint64_t;
        }
        c = next;
    }
}

/// Open and close control endpoints from their owning server turn. Clients
/// remain registered after leaving the active list so endpoint FIFO events can
/// reach the owner until the join set and every terminal fence are consumed.
pub(crate) unsafe fn control_lifecycle_dispatch(io: &mut IoContext<'_>) {
    let client_pointers = io
        .model_handle()
        .with_registry(|registry| registry.client_pointers());
    for c in client_pointers {
        let cs = (*c).control_state;
        if cs.is_null() {
            continue;
        }
        let endpoints = unique_control_endpoints(cs);
        match (*cs).lifecycle {
            CONTROL_LIFECYCLE_OPEN_PENDING => {
                let read = (*cs).read_endpoint.get();
                let write = (*cs).write_endpoint.get();
                for &endpoint in &endpoints {
                    if endpoint == read && read != write && (*cs).read_ready == 0 {
                        continue;
                    }
                    (*endpoint).open(io);
                }
                (*cs).lifecycle = CONTROL_LIFECYCLE_ACTIVE;
                if endpoints
                    .iter()
                    .any(|endpoint| (**endpoint).terminal.is_some())
                {
                    eprintln!("control endpoint open failed");
                    (*c).flags |= CLIENT_EXIT as uint64_t;
                }
            }
            CONTROL_LIFECYCLE_ACTIVE => {
                let read = (*cs).read_endpoint.get();
                let write = (*cs).write_endpoint.get();
                if (*cs).read_ready != 0
                    && !read.is_null()
                    && read != write
                    && (*read).source().is_none()
                {
                    (*read).open(io);
                    if (*read).terminal.is_some() {
                        eprintln!("control endpoint open failed");
                        (*c).flags |= CLIENT_EXIT as uint64_t;
                    }
                }
            }
            CONTROL_LIFECYCLE_CLOSE_REQUESTED
            | CONTROL_LIFECYCLE_CLOSING
            | CONTROL_LIFECYCLE_CLOSE_UNOPENED => {
                let close_unopened = (*cs).lifecycle == CONTROL_LIFECYCLE_CLOSE_UNOPENED;
                let close_endpoints: Vec<_> = endpoints
                    .iter()
                    .copied()
                    .filter(|endpoint| close_unopened || (**endpoint).source().is_some())
                    .collect();
                let result = if (*cs).lifecycle != CONTROL_LIFECYCLE_CLOSING {
                    (*cs).lifecycle = CONTROL_LIFECYCLE_CLOSING;
                    begin_close_set(io, &close_endpoints)
                } else {
                    poll_close_set(io, &close_endpoints)
                };
                match result {
                    Ok(CoreStep::Complete) => control_finalize(c, endpoints),
                    Ok(CoreStep::Pending(_)) => {}
                    Err(error @ EndpointCloseError::ContinuationFailed(_)) => {
                        control_report_close_failure(cs, &error);
                        control_finalize(c, endpoints);
                    }
                    Err(error) => control_report_close_failure(cs, &error),
                }
            }
            _ => unreachable!("invalid control lifecycle"),
        }
    }
}

unsafe fn control_report_close_failure(cs: *mut control_state, error: &EndpointCloseError) {
    if (*cs).close_failure_reported == 0 {
        eprintln!("control endpoint close failed: {error:?}");
        (*cs).close_failure_reported = 1;
    }
}

/// Route an endpoint task event to the control client owning `source`.
pub(crate) unsafe fn control_endpoint_event(
    io: &mut IoContext<'_>,
    source: ResourceEpoch,
    event: &JobDriverEvent,
) -> bool {
    let client_pointers = io
        .model_handle()
        .with_registry(|registry| registry.client_pointers());
    for c in client_pointers {
        let cs = (*c).control_state;
        if !cs.is_null() {
            let read = (*cs).read_endpoint.get();
            let write = (*cs).write_endpoint.get();
            let is_read = !read.is_null() && (*read).is_source(source);
            let is_write = !write.is_null() && (*write).is_source(source);
            if is_read || is_write {
                if is_read {
                    (*read).observe(event);
                }
                if is_write && !std::ptr::eq(read, write) {
                    (*write).observe(event);
                }
                match event {
                    JobDriverEvent::Output { .. } if is_read => control_read_lines(c),
                    JobDriverEvent::Output { .. } => {}
                    JobDriverEvent::WriteProgress { .. } if is_write => {
                        if control_write_queue(cs) <= CONTROL_BUFFER_LOW as size_t {
                            control_encode(c);
                        }
                    }
                    JobDriverEvent::WriteProgress { .. } => {}
                    JobDriverEvent::Terminal { cause, .. } if is_read => {
                        if *cause != JobTerminalCause::Cancelled
                            && (*c).flags & CLIENT_DEAD as uint64_t == 0
                        {
                            (*cs).read_eof_pending = 1;
                        }
                    }
                    JobDriverEvent::Terminal { cause, .. } => {
                        if *cause != JobTerminalCause::Cancelled
                            && (*c).flags & CLIENT_DEAD as uint64_t == 0
                        {
                            (*c).flags |= CLIENT_EXIT as uint64_t;
                        }
                    }
                }
                return true;
            }
        }
    }
    false
}

/// Parse complete lines from the read endpoint (upstream control_read_callback
/// with evbuffer_readln EOL_LF); a trailing partial line stays buffered.
unsafe fn control_read_lines(c: *mut client) {
    let cs = (*c).control_state;
    let read = (*cs).read_endpoint.get();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut state: *mut cmdq_state = ::core::ptr::null_mut::<cmdq_state>();
    let mut status: cmd_parse_status = cmd_parse_status::CMD_PARSE_ERROR;
    loop {
        let Some(newline) = (*read).ingress.iter().position(|byte| *byte == b'\n') else {
            break;
        };
        let raw: Vec<u8> = (*read).ingress.drain(..=newline).collect();
        let mut text = &raw[..newline];
        if text.ends_with(b"\r") {
            text = &text[..text.len() - 1];
        }
        let mut owned = Vec::with_capacity(text.len() + 1);
        owned.extend_from_slice(text);
        owned.push(0);
        line = xstrdup(owned.as_ptr().cast());
        log_debug(
            b"%s: %s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"control_read_callback\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            line,
        );
        if *line as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            free(line as *mut ::core::ffi::c_void);
            (*c).flags |= CLIENT_EXIT as uint64_t;
            break;
        } else {
            #[cfg(soma_internal_resource_probe)]
            if crate::runtime::probe::is_request(std::ffi::CStr::from_ptr(line).to_bytes()) {
                let response = crate::runtime::probe::handle_request(
                    std::ffi::CStr::from_ptr(line).to_bytes(),
                );
                let response = std::ffi::CString::new(response)
                    .expect("internal resource probe response contains NUL");
                control_write(
                    c,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    response.as_ptr(),
                );
                free(line as *mut ::core::ffi::c_void);
                continue;
            }
            state = cmdq_new_state(
                ::core::ptr::null_mut::<cmd_find_state>(),
                ::core::ptr::null_mut::<key_event>(),
                CMDQ_STATE_CONTROL,
            );
            status = cmd_parse_and_append(
                line,
                ::core::ptr::null_mut::<cmd_parse_input>(),
                c,
                state,
                &raw mut error,
            );
            if status.0 == cmd_parse_status::CMD_PARSE_ERROR.0 {
                cmdq_append(
                    c,
                    cmdq_get_callback1(
                        b"control_error\0".as_ptr() as *const ::core::ffi::c_char,
                        Some(
                            control_error
                                as unsafe extern "C" fn(
                                    *mut cmdq_item,
                                    *mut ::core::ffi::c_void,
                                    &mut crate::app::driver::IoContext<'_>,
                                )
                                    -> cmd_retval,
                        ),
                        error as *mut ::core::ffi::c_void,
                    ),
                );
            }
            cmdq_free_state(state);
            free(line as *mut ::core::ffi::c_void);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_all_done(mut c: *mut client) -> ::core::ffi::c_int {
    let mut cs: *mut control_state = (*c).control_state;
    if !(*cs).all_blocks.tqh_first.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    return (control_write_queue(cs) == 0 as size_t) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_wait_exit(mut fd: ::core::ffi::c_int) {
    let mut pfd: pollfd = pollfd {
        fd: 0,
        events: 0,
        revents: 0,
    };
    let mut evb: *mut evbuffer = ::core::ptr::null_mut::<evbuffer>();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut n: ::core::ffi::c_int = 0;
    evb = evbuffer_new() as *mut evbuffer;
    if evb.is_null() {
        fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
    }
    loop {
        line = evbuffer_readln(
            evb,
            ::core::ptr::null_mut::<size_t>(),
            evbuffer_eol_style::EVBUFFER_EOL_LF,
        );
        if !line.is_null() {
            if *line as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                free(line as *mut ::core::ffi::c_void);
                break;
            } else {
                free(line as *mut ::core::ffi::c_void);
            }
        } else {
            memset(
                &raw mut pfd as *mut ::core::ffi::c_void,
                0 as ::core::ffi::c_int,
                ::core::mem::size_of::<pollfd>(),
            );
            pfd.fd = fd;
            pfd.events = POLLIN as ::core::ffi::c_short;
            if poll(&raw mut pfd, 1 as nfds_t, INFTIM) == -1 as ::core::ffi::c_int {
                if *__errno_location() != EINTR {
                    break;
                }
            } else {
                n = evbuffer_read(evb, fd, -1 as ::core::ffi::c_int);
                if n == 0 as ::core::ffi::c_int {
                    break;
                }
                if n == -1 as ::core::ffi::c_int
                    && *__errno_location() != EAGAIN
                    && *__errno_location() != EINTR
                {
                    break;
                }
            }
        }
    }
    evbuffer_free(evb);
}
unsafe extern "C" fn control_flush_all_blocks(mut c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cb1: *mut control_block = ::core::ptr::null_mut::<control_block>();
    #[cfg(soma_internal_resource_probe)]
    let probe_before = control_write_queue(cs);
    cb = (*cs).all_blocks.tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb).all_entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if (*cb).size != 0 as size_t {
            break;
        }
        log_debug(
            b"%s: %s: flushing line: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"control_flush_all_blocks\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            (*cb).line,
        );
        control_queue_raw(cs, (*cb).line.cast(), strlen((*cb).line));
        control_queue_bytes(cs, b"\n");
        control_free_block(cs, cb);
        cb = cb1;
    }
    #[cfg(soma_internal_resource_probe)]
    crate::runtime::probe::observe_control_queue(
        (*c).pid,
        "control_flush_all_blocks",
        probe_before,
        control_write_queue(cs),
    );
}
unsafe extern "C" fn control_append_data(
    mut c: *mut client,
    mut cp: *mut control_pane,
    mut age: uint64_t,
    mut message: *mut evbuffer,
    mut wp: *mut window_pane,
    mut size: size_t,
) -> *mut evbuffer {
    let mut new_data: *mut u_char = ::core::ptr::null_mut::<u_char>();
    let mut new_size: size_t = 0;
    let mut start: size_t = 0;
    let mut i: u_int = 0;
    if message.is_null() {
        message = evbuffer_new() as *mut evbuffer;
        if message.is_null() {
            fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
        }
        if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_PAUSEAFTER != 0 {
            evbuffer_add_printf(
                message,
                b"%%extended-output %%%u %llu : \0".as_ptr() as *const ::core::ffi::c_char,
                (*wp).id.get(),
                age as ::core::ffi::c_ulonglong,
            );
        } else {
            evbuffer_add_printf(
                message,
                b"%%output %%%u \0".as_ptr() as *const ::core::ffi::c_char,
                (*wp).id.get(),
            );
        }
    }
    new_data =
        window_pane_get_new_data(wp, &raw mut (*cp).offset, &raw mut new_size) as *mut u_char;
    if new_size < size {
        fatalx(
            b"not enough data: %zu < %zu\0".as_ptr() as *const ::core::ffi::c_char,
            new_size,
            size,
        );
    }
    i = 0 as u_int;
    while (i as size_t) < size {
        if (*new_data.offset(i as isize) as ::core::ffi::c_int) < ' ' as ::core::ffi::c_int
            || *new_data.offset(i as isize) as ::core::ffi::c_int == '\\' as ::core::ffi::c_int
        {
            evbuffer_add_printf(
                message,
                b"\\%03o\0".as_ptr() as *const ::core::ffi::c_char,
                *new_data.offset(i as isize) as ::core::ffi::c_int,
            );
        } else {
            start = i as size_t;
            while (i.wrapping_add(1 as u_int) as size_t) < size
                && *new_data.offset(i.wrapping_add(1 as u_int) as isize) as ::core::ffi::c_int
                    >= ' ' as ::core::ffi::c_int
                && *new_data.offset(i.wrapping_add(1 as u_int) as isize) as ::core::ffi::c_int
                    != '\\' as ::core::ffi::c_int
            {
                i = i.wrapping_add(1);
            }
            evbuffer_add(
                message,
                new_data.offset(start as isize) as *const ::core::ffi::c_void,
                (i as size_t).wrapping_sub(start).wrapping_add(1 as size_t),
            );
        }
        i = i.wrapping_add(1);
    }
    window_pane_update_used_data(wp, &raw mut (*cp).offset, size);
    return message;
}
unsafe extern "C" fn control_write_data(mut c: *mut client, mut message: *mut evbuffer) {
    let mut cs: *mut control_state = (*c).control_state;
    #[cfg(soma_internal_resource_probe)]
    let probe_before = control_write_queue(cs);
    log_debug(
        b"%s: %s: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_write_data\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        evbuffer_get_length(message as *const evbuffer) as ::core::ffi::c_int,
        evbuffer_pullup(message, -1 as ssize_t),
    );
    evbuffer_add(
        message,
        b"\n\0".as_ptr() as *const ::core::ffi::c_char as *const ::core::ffi::c_void,
        1 as size_t,
    );
    let len = evbuffer_get_length(message as *const evbuffer);
    control_queue_raw(cs, evbuffer_pullup(message, -1 as ssize_t), len);
    #[cfg(soma_internal_resource_probe)]
    crate::runtime::probe::observe_control_queue(
        (*c).pid,
        "control_write_data",
        probe_before,
        control_write_queue(cs),
    );
    evbuffer_free(message);
}
unsafe extern "C" fn control_write_pending(
    mut c: *mut client,
    mut cp: *mut control_pane,
    mut limit: size_t,
) -> ::core::ffi::c_int {
    let mut cs: *mut control_state = (*c).control_state;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut message: *mut evbuffer = ::core::ptr::null_mut::<evbuffer>();
    let mut used: size_t = 0 as size_t;
    let mut size: size_t = 0;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cb1: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut age: uint64_t = 0;
    let mut t: uint64_t = get_timer();
    wp = control_window_pane(c, (*cp).pane);
    if wp.is_null() || (*wp).fd == -1 as ::core::ffi::c_int {
        cb = (*cp).blocks.tqh_first;
        while !cb.is_null() && {
            cb1 = (*cb).entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            if !(*cb).entry.tqe_next.is_null() {
                (*(*cb).entry.tqe_next).entry.tqe_prev = (*cb).entry.tqe_prev;
            } else {
                (*cp).blocks.tqh_last = (*cb).entry.tqe_prev;
            }
            *(*cb).entry.tqe_prev = (*cb).entry.tqe_next;
            control_free_block(cs, cb);
            cb = cb1;
        }
        control_flush_all_blocks(c);
        return 0 as ::core::ffi::c_int;
    }
    while used != limit && !(*cp).blocks.tqh_first.is_null() {
        if control_check_age(c, wp, cp) != 0 {
            if !message.is_null() {
                evbuffer_free(message);
            }
            message = ::core::ptr::null_mut::<evbuffer>();
            break;
        } else {
            cb = (*cp).blocks.tqh_first;
            if (*cb).t < t {
                age = t.wrapping_sub((*cb).t);
            } else {
                age = 0 as uint64_t;
            }
            log_debug(
                b"%s: %s: output block %zu (age %llu) for %%%u (used %zu/%zu)\0".as_ptr()
                    as *const ::core::ffi::c_char,
                b"control_write_pending\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
                (*cb).size,
                age as ::core::ffi::c_ulonglong,
                (*cp).pane,
                used,
                limit,
            );
            size = (*cb).size;
            if size > limit.wrapping_sub(used) {
                size = limit.wrapping_sub(used);
            }
            used = used.wrapping_add(size);
            message = control_append_data(c, cp, age, message, wp, size);
            (*cb).size = (*cb).size.wrapping_sub(size);
            if (*cb).size == 0 as size_t {
                if !(*cb).entry.tqe_next.is_null() {
                    (*(*cb).entry.tqe_next).entry.tqe_prev = (*cb).entry.tqe_prev;
                } else {
                    (*cp).blocks.tqh_last = (*cb).entry.tqe_prev;
                }
                *(*cb).entry.tqe_prev = (*cb).entry.tqe_next;
                control_free_block(cs, cb);
                cb = (*cs).all_blocks.tqh_first;
                if !cb.is_null() && (*cb).size == 0 as size_t {
                    if !wp.is_null() && !message.is_null() {
                        control_write_data(c, message);
                        message = ::core::ptr::null_mut::<evbuffer>();
                    }
                    control_flush_all_blocks(c);
                }
            }
        }
    }
    if !message.is_null() {
        control_write_data(c, message);
    }
    return !(*cp).blocks.tqh_first.is_null() as ::core::ffi::c_int;
}
/// Encode pending pane output up to CONTROL_BUFFER_HIGH bytes in flight
/// (upstream control_write_callback, minus the EV_WRITE enable/disable).
unsafe fn control_encode(c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    let mut cp1: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    let mut space: size_t = 0;
    let mut limit: size_t = 0;
    if cs.is_null() {
        return;
    }
    control_flush_all_blocks(c);
    while control_write_queue(cs) < CONTROL_BUFFER_HIGH as size_t {
        if (*cs).pending_count == 0 as u_int {
            break;
        }
        space = (CONTROL_BUFFER_HIGH as size_t).wrapping_sub(control_write_queue(cs));
        log_debug(
            b"%s: %s: %zu bytes available, %u panes\0".as_ptr() as *const ::core::ffi::c_char,
            b"control_write_callback\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            space,
            (*cs).pending_count,
        );
        limit = space
            .wrapping_div((*cs).pending_count as size_t)
            .wrapping_div(3 as size_t);
        if limit < CONTROL_WRITE_MINIMUM as size_t {
            limit = CONTROL_WRITE_MINIMUM as size_t;
        }
        cp = (*cs).pending_list.tqh_first;
        while !cp.is_null() && {
            cp1 = (*cp).pending_entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            if control_write_queue(cs) >= CONTROL_BUFFER_HIGH as size_t {
                break;
            }
            if control_write_pending(c, cp, limit) == 0 {
                if !(*cp).pending_entry.tqe_next.is_null() {
                    (*(*cp).pending_entry.tqe_next).pending_entry.tqe_prev =
                        (*cp).pending_entry.tqe_prev;
                } else {
                    (*cs).pending_list.tqh_last = (*cp).pending_entry.tqe_prev;
                }
                *(*cp).pending_entry.tqe_prev = (*cp).pending_entry.tqe_next;
                (*cp).pending_flag = 0 as ::core::ffi::c_int;
                (*cs).pending_count = (*cs).pending_count.wrapping_sub(1);
            }
            cp = cp1;
        }
    }
}
unsafe extern "C" fn control_sub_change(
    mut change: *mut monitor_change,
    _data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = (*change).c;
    let mut s: *mut session = (*change).s;
    let mut wl: *mut winlink = (*change).wl;
    let mut wp: *mut window_pane = (*change).wp;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    if !wp.is_null() {
        w = (*wp).window as *mut window;
        control_notify_write(
            c,
            b"%%subscription-changed %s $%u @%u %u %%%u : %s\0".as_ptr()
                as *const ::core::ffi::c_char,
            (*change).name,
            (*s).id.get(),
            (*w).id.get(),
            (*wl).idx,
            (*wp).id.get(),
            (*change).value,
        );
    } else if !wl.is_null() {
        w = (*wl).window;
        control_notify_write(
            c,
            b"%%subscription-changed %s $%u @%u %u - : %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*change).name,
            (*s).id.get(),
            (*w).id.get(),
            (*wl).idx,
            (*change).value,
        );
    } else {
        control_notify_write(
            c,
            b"%%subscription-changed %s $%u - - - : %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*change).name,
            (*s).id.get(),
            (*change).value,
        );
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_start(mut c: *mut client) {
    let mut cs: *mut control_state = ::core::ptr::null_mut::<control_state>();
    if (*c).flags & CLIENT_CONTROLCONTROL as uint64_t != 0 {
        close((*c).out_fd);
        (*c).out_fd = -1 as ::core::ffi::c_int;
    }
    (*c).control_state =
        xcalloc(1 as size_t, ::core::mem::size_of::<control_state>()) as *mut control_state;
    cs = (*c).control_state as *mut control_state;
    (*cs).panes.rbh_root = ::core::ptr::null_mut::<control_pane>();
    (*cs).windows.rbh_root = ::core::ptr::null_mut::<control_window>();
    (*cs).pending_list.tqh_first = ::core::ptr::null_mut::<control_pane>();
    (*cs).pending_list.tqh_last = &raw mut (*cs).pending_list.tqh_first;
    (*cs).all_blocks.tqh_first = ::core::ptr::null_mut::<control_block>();
    (*cs).all_blocks.tqh_last = &raw mut (*cs).all_blocks.tqh_first;
    (*cs).deferred.tqh_first = ::core::ptr::null_mut::<control_line>();
    (*cs).deferred.tqh_last = &raw mut (*cs).deferred.tqh_first;
    (*cs).subs = monitor_create_client(
        c,
        Some(
            control_sub_change
                as unsafe extern "C" fn(*mut monitor_change, *mut ::core::ffi::c_void) -> (),
        ),
        NULL,
    ) as *mut monitor_set;
    let key = (*c).model_key.expect("control client missing model key");
    // Reading is enabled by control_ready (upstream EV_READ enable). The owner
    // pump opens and closes both endpoints; `fd`/`out_fd` remain non-owning raw
    // numbers until the close barrier completes.
    (*cs).read_endpoint = EndpointHandle::new(NativeEndpoint::create(
        OwnedFd::from_raw_fd((*c).fd),
        ModelLink::Control(key),
        false,
        true,
    ));
    if (*c).flags & CLIENT_CONTROLCONTROL as uint64_t != 0 {
        (*cs).write_endpoint = (*cs).read_endpoint;
    } else {
        ((*cs).write_endpoint, (*cs).write_immediate) =
            control_create_write_target(OwnedFd::from_raw_fd((*c).out_fd), ModelLink::Control(key));
    }
    if (*c).flags & CLIENT_CONTROLCONTROL as uint64_t != 0 {
        control_queue_bytes(cs, b"\x1BP1000p");
    }
    (*cs).lifecycle = CONTROL_LIFECYCLE_OPEN_PENDING;
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_ready(mut c: *mut client) {
    let cs = (*c).control_state;
    (*cs).read_ready = 1;
    let read = (*cs).read_endpoint.get();
    if !read.is_null() {
        (*read).set_read_enabled(true);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_discard(mut c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_panes_RB_MINMAX(&raw mut (*cs).panes, RB_NEGINF);
    while !cp.is_null() {
        control_discard_pane(c, cp);
        cp = control_panes_RB_NEXT(cp);
    }
    let read = (*cs).read_endpoint.get();
    if !read.is_null() {
        (*read).set_read_enabled(false);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_discard_all(mut c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cb1: *mut control_block = ::core::ptr::null_mut::<control_block>();
    control_discard(c);
    cb = (*cs).all_blocks.tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb).all_entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        control_free_block(cs, cb);
        cb = cb1;
    }
    (*cs).queued_reply_bytes = 0 as size_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_stop(mut c: *mut client) {
    let cs: *mut control_state = (*c).control_state;
    if cs.is_null()
        || matches!(
            (*cs).lifecycle,
            CONTROL_LIFECYCLE_CLOSE_REQUESTED
                | CONTROL_LIFECYCLE_CLOSING
                | CONTROL_LIFECYCLE_CLOSE_UNOPENED
        )
    {
        return;
    }
    monitor_destroy((*cs).subs);
    (*cs).subs = ::core::ptr::null_mut();
    (*cs).encode_requested = 0;
    let read = (*cs).read_endpoint.get();
    if !read.is_null() {
        (*read).set_read_enabled(false);
    }
    (*cs).lifecycle = if (*cs).lifecycle == CONTROL_LIFECYCLE_OPEN_PENDING {
        CONTROL_LIFECYCLE_CLOSE_UNOPENED
    } else {
        CONTROL_LIFECYCLE_CLOSE_REQUESTED
    };
}

unsafe fn control_finalize(c: *mut client, endpoints: Vec<*mut NativeEndpoint>) {
    let cs: *mut control_state = (*c).control_state;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cb1: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cw: *mut control_window = ::core::ptr::null_mut::<control_window>();
    let mut cw1: *mut control_window = ::core::ptr::null_mut::<control_window>();
    let mut cl: *mut control_line = ::core::ptr::null_mut::<control_line>();
    let mut cl1: *mut control_line = ::core::ptr::null_mut::<control_line>();
    if cs.is_null() {
        return;
    }
    let immediate = (*cs).write_immediate.cast::<ImmediateControlOutput>();
    if !(*cs).subs.is_null() {
        monitor_destroy((*cs).subs);
    }
    cl = (*cs).deferred.tqh_first;
    while !cl.is_null() && {
        cl1 = (*cl).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if !(*cl).entry.tqe_next.is_null() {
            (*(*cl).entry.tqe_next).entry.tqe_prev = (*cl).entry.tqe_prev;
        } else {
            (*cs).deferred.tqh_last = (*cl).entry.tqe_prev;
        }
        *(*cl).entry.tqe_prev = (*cl).entry.tqe_next;
        free((*cl).line as *mut ::core::ffi::c_void);
        free(cl as *mut ::core::ffi::c_void);
        cl = cl1;
    }
    (*cs).read_endpoint = EndpointHandle::NULL;
    (*cs).write_endpoint = EndpointHandle::NULL;
    control_reset_offsets(c);
    cw = control_windows_RB_MINMAX(&raw mut (*cs).windows, RB_NEGINF);
    while !cw.is_null() && {
        cw1 = control_windows_RB_NEXT(cw);
        1 as ::core::ffi::c_int != 0
    } {
        control_windows_RB_REMOVE(&raw mut (*cs).windows, cw);
        free(cw as *mut ::core::ffi::c_void);
        cw = cw1;
    }
    cb = (*cs).all_blocks.tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb).all_entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        control_free_block(cs, cb);
        cb = cb1;
    }
    (*c).control_state = ::core::ptr::null_mut::<control_state>();
    free(cs as *mut ::core::ffi::c_void);
    if !immediate.is_null() {
        drop(Box::from_raw(immediate));
    }
    for endpoint in endpoints {
        drop(Box::from_raw(endpoint));
    }
    (*c).fd = -1 as ::core::ffi::c_int;
    (*c).out_fd = -1 as ::core::ffi::c_int;
    server_client_control_closed(c);
}

#[cfg(test)]
#[path = "immediate_output_tests.rs"]
mod immediate_output_tests;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_add_sub(
    mut c: *mut client,
    mut name: *const ::core::ffi::c_char,
    mut r#type: monitor_type,
    mut id: ::core::ffi::c_int,
    mut format: *const ::core::ffi::c_char,
) {
    let mut cs: *mut control_state = (*c).control_state;
    monitor_add((*cs).subs, name, r#type, id, format, MONITOR_NOTIFY_INITIAL);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_remove_sub(
    mut c: *mut client,
    mut name: *const ::core::ffi::c_char,
) {
    let mut cs: *mut control_state = (*c).control_state;
    monitor_remove((*cs).subs, name);
}
