use crate::src::platform::libc_bindings::{
    __errno_location, close, dup, fclose, ferror, fopen, fread, free, fwrite, memcpy, open, strcmp,
    strlen, strncmp,
};
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::tty::tty;
use std::collections::BTreeMap;
use std::ops::Bound;

pub use crate::src::ipc::imsg::imsg;
pub use crate::src::command::arguments::args;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, window_pane};
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;


unsafe extern "C" {
    #[link_name = "soma_event_once"]
    unsafe fn event_once(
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
        _: *const timeval,
    ) -> ::core::ffi::c_int;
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
    #[link_name = "soma_evbuffer_add_vprintf"]
    unsafe fn evbuffer_add_vprintf(
        buf: *mut evbuffer,
        fmt: *const ::core::ffi::c_char,
        ap: ::core::ffi::VaList,
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_evbuffer_drain"]
    unsafe fn evbuffer_drain(buf: *mut evbuffer, len: size_t) -> ::core::ffi::c_int;
    #[link_name = "soma_evbuffer_pullup"]
    unsafe fn evbuffer_pullup(
        buf: *mut evbuffer,
        size: ssize_t,
    ) -> *mut ::core::ffi::c_uchar;
    #[link_name = "soma_bufferevent_free"]
    unsafe fn bufferevent_free(bufev: *mut bufferevent);
    #[link_name = "soma_bufferevent_get_input"]
    unsafe fn bufferevent_get_input(bufev: *mut bufferevent) -> *mut evbuffer;
    #[link_name = "soma_bufferevent_get_output"]
    unsafe fn bufferevent_get_output(bufev: *mut bufferevent) -> *mut evbuffer;
    #[link_name = "soma_bufferevent_write"]
    unsafe fn bufferevent_write(
        bufev: *mut bufferevent,
        data: *const ::core::ffi::c_void,
        size: size_t,
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_bufferevent_enable"]
    unsafe fn bufferevent_enable(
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
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xrealloc(
        _: *mut ::core::ffi::c_void,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn find_home() -> *const ::core::ffi::c_char;
    unsafe fn proc_send(
        _: *mut tmuxpeer,
        _: msgtype,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_void,
        _: size_t,
    ) -> ::core::ffi::c_int;
    unsafe fn server_client_unref(_: *mut client);
    unsafe fn server_client_get_cwd(
        _: *mut client,
        _: *mut session,
    ) -> *const ::core::ffi::c_char;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::src::platform::libc_bindings::{
    FILE, size_t, ssize_t, timeval, u_char, u_int, u_short, uint32_t,
    uint64_t,
};
pub use crate::runtime::{bufferevent, bufferevent_data_cb, bufferevent_event_cb, evbuffer, event};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct ibuf {
    pub entry: C2Rust_Unnamed_10,
    pub buf: *mut ::core::ffi::c_uchar,
    pub size: size_t,
    pub max: size_t,
    pub wpos: size_t,
    pub rpos: size_t,
    pub fd: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_10 {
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
pub struct msg_read_open {
    pub stream: ::core::ffi::c_int,
    pub fd: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_read_data {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_read_done {
    pub stream: ::core::ffi::c_int,
    pub error: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_read_cancel {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_open {
    pub stream: ::core::ffi::c_int,
    pub fd: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_data {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_ready {
    pub stream: ::core::ffi::c_int,
    pub error: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_close {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_done {
    pub stream: ::core::ffi::c_int,
    pub error: ::core::ffi::c_int,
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
pub use crate::src::platform::libc_bindings::{
    E2BIG, EBADF, EINVAL, EIO, ENOMEM, O_APPEND, O_CREAT, O_NONBLOCK, O_RDONLY, O_WRONLY,
    STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO,
};
pub use crate::src::platform::libc_bindings::NULL;
pub const RB_BLACK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const RB_RED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const EV_TIMEOUT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const EV_READ: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const EV_WRITE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const BEV_EVENT_ERROR: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const EVBUFFER_ERROR: ::core::ffi::c_int = BEV_EVENT_ERROR;
pub const IMSG_HEADER_SIZE: usize = ::core::mem::size_of::<imsg_hdr>();
pub const MAX_IMSGSIZE: ::core::ffi::c_int = 16384 as ::core::ffi::c_int;
pub const CLIENT_ATTACHED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_WRITE_ACK: ::core::ffi::c_ulonglong = 0x4000000000
    as ::core::ffi::c_ulonglong;
static mut file_next_stream: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
static mut CLIENT_FILE_TREES: BTreeMap<usize, BTreeMap<::core::ffi::c_int, *mut client_file>> =
    BTreeMap::new();
static mut CLIENT_FILE_OWNER: BTreeMap<usize, usize> = BTreeMap::new();
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_PREV(
    mut elm: *mut client_file,
) -> *mut client_file {
    let Some(head) = (*(&raw mut CLIENT_FILE_OWNER)).get(&(elm as usize)).copied() else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut CLIENT_FILE_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range(..(*elm).stream)
        .next_back()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_NEXT(
    mut elm: *mut client_file,
) -> *mut client_file {
    let Some(head) = (*(&raw mut CLIENT_FILE_OWNER)).get(&(elm as usize)).copied() else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut CLIENT_FILE_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded((*elm).stream), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_NFIND(
    mut head: *mut client_files,
    mut elm: *mut client_file,
) -> *mut client_file {
    return (*(&raw mut CLIENT_FILE_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.range((*elm).stream..).next().map(|(_, ptr)| *ptr))
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_MINMAX(
    mut head: *mut client_files,
    mut val: ::core::ffi::c_int,
) -> *mut client_file {
    let Some(tree) = (*(&raw mut CLIENT_FILE_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_REMOVE(
    mut head: *mut client_files,
    mut elm: *mut client_file,
) -> *mut client_file {
    (*(&raw mut CLIENT_FILE_OWNER)).remove(&(elm as usize));
    let trees = &raw mut CLIENT_FILE_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&(*elm).stream);
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_INSERT(
    mut head: *mut client_files,
    mut elm: *mut client_file,
) -> *mut client_file {
    let tree = (*(&raw mut CLIENT_FILE_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry((*elm).stream) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut CLIENT_FILE_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<client_file>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_FIND(
    mut head: *mut client_files,
    mut elm: *mut client_file,
) -> *mut client_file {
    return (*(&raw mut CLIENT_FILE_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&(*elm).stream))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn file_get_path(
    mut c: *mut client,
    mut file: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut home: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut full_path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if strncmp(file, b"~/\0".as_ptr() as *const ::core::ffi::c_char, 2 as size_t)
        != 0 as ::core::ffi::c_int
    {
        path = xstrdup(file);
    } else {
        home = find_home();
        if home.is_null() {
            home = b"\0".as_ptr() as *const ::core::ffi::c_char;
        }
        xasprintf(
            &raw mut path,
            b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            home,
            file.offset(1 as ::core::ffi::c_int as isize),
        );
    }
    if *path as ::core::ffi::c_int == '/' as ::core::ffi::c_int {
        return path;
    }
    xasprintf(
        &raw mut full_path,
        b"%s/%s\0".as_ptr() as *const ::core::ffi::c_char,
        server_client_get_cwd(c, ::core::ptr::null_mut::<session>()),
        path,
    );
    free(path as *mut ::core::ffi::c_void);
    return full_path;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_cmp(
    mut cf1: *mut client_file,
    mut cf2: *mut client_file,
) -> ::core::ffi::c_int {
    if (*cf1).stream < (*cf2).stream {
        return -1 as ::core::ffi::c_int;
    }
    if (*cf1).stream > (*cf2).stream {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_create_with_peer(
    mut peer: *mut tmuxpeer,
    mut files: *mut client_files,
    mut stream: ::core::ffi::c_int,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) -> *mut client_file {
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    cf = xcalloc(1 as size_t, ::core::mem::size_of::<client_file>()) as *mut client_file;
    (*cf).c = ::core::ptr::null_mut::<client>();
    (*cf).references = 1 as ::core::ffi::c_int;
    (*cf).stream = stream;
    (*cf).buffer = evbuffer_new() as *mut evbuffer;
    if (*cf).buffer.is_null() {
        fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
    }
    (*cf).cb = cb;
    (*cf).data = cbdata;
    (*cf).peer = peer;
    (*cf).tree = files as *mut client_files;
    client_files_RB_INSERT(files, cf);
    return cf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_create_with_client(
    mut c: *mut client,
    mut stream: ::core::ffi::c_int,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) -> *mut client_file {
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    if !c.is_null() && (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
        c = ::core::ptr::null_mut::<client>();
    }
    cf = xcalloc(1 as size_t, ::core::mem::size_of::<client_file>()) as *mut client_file;
    (*cf).c = c as *mut client;
    (*cf).references = 1 as ::core::ffi::c_int;
    (*cf).stream = stream;
    (*cf).buffer = evbuffer_new() as *mut evbuffer;
    if (*cf).buffer.is_null() {
        fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
    }
    (*cf).cb = cb;
    (*cf).data = cbdata;
    if !(*cf).c.is_null() {
        (*cf).peer = (*(*cf).c).peer;
        (*cf).tree = &raw mut (*(*cf).c).files as *mut client_files;
        client_files_RB_INSERT(
            &raw mut (*(*cf).c).files as *mut client_files,
            cf,
        );
        (*(*cf).c).references += 1;
    }
    return cf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_free(mut cf: *mut client_file) {
    (*cf).references -= 1;
    if (*cf).references != 0 as ::core::ffi::c_int {
        return;
    }
    evbuffer_free((*cf).buffer);
    free((*cf).path as *mut ::core::ffi::c_void);
    if !(*cf).tree.is_null() {
        client_files_RB_REMOVE((*cf).tree, cf);
    }
    if !(*cf).c.is_null() {
        server_client_unref((*cf).c);
    }
    free(cf as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn file_fire_done_cb(
    _fd: ::core::ffi::c_int,
    _events: ::core::ffi::c_short,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut cf: *mut client_file = arg as *mut client_file;
    let mut c: *mut client = (*cf).c;
    if (*cf).cb.is_some()
        && ((*cf).closed != 0 || c.is_null()
            || !(*c).flags & CLIENT_DEAD as uint64_t != 0)
    {
        (*cf)
            .cb
            .expect(
                "non-null function pointer",
            )(
            c,
            (*cf).path,
            (*cf).error,
            1 as ::core::ffi::c_int,
            (*cf).buffer,
            (*cf).data,
        );
    }
    file_free(cf);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_fire_done(mut cf: *mut client_file) {
    event_once(
        -1 as ::core::ffi::c_int,
        EV_TIMEOUT as ::core::ffi::c_short,
        Some(
            file_fire_done_cb
                as unsafe extern "C" fn(
                    ::core::ffi::c_int,
                    ::core::ffi::c_short,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        cf as *mut ::core::ffi::c_void,
        ::core::ptr::null::<timeval>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_fire_read(mut cf: *mut client_file) {
    if (*cf).cb.is_some() {
        (*cf)
            .cb
            .expect(
                "non-null function pointer",
            )(
            (*cf).c,
            (*cf).path,
            (*cf).error,
            0 as ::core::ffi::c_int,
            (*cf).buffer,
            (*cf).data,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_can_print(mut c: *mut client) -> ::core::ffi::c_int {
    if c.is_null() || (*c).flags & CLIENT_ATTACHED as uint64_t != 0
        || (*c).flags & CLIENT_DEAD as uint64_t != 0
        || (*c).flags & CLIENT_CONTROL as uint64_t != 0
    {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_print(
    mut c: *mut client,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut ap: ::core::ffi::VaList;
    ap = c2rust_args.clone();
    file_vprint(c, fmt, ap.clone());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_vprint(
    mut c: *mut client,
    mut fmt: *const ::core::ffi::c_char,
    mut ap: ::core::ffi::VaList,
) {
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut msg: msg_write_open = msg_write_open {
        stream: 0,
        fd: 0,
        flags: 0,
    };
    if file_can_print(c) == 0 {
        return;
    }
    find.stream = 1 as ::core::ffi::c_int;
    cf = client_files_RB_FIND(
        &raw mut (*c).files as *mut client_files,
        &raw mut find,
    );
    if cf.is_null() {
        cf = file_create_with_client(c, 1 as ::core::ffi::c_int, None, NULL);
        (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
        evbuffer_add_vprintf((*cf).buffer, fmt, ap.clone());
        msg.stream = 1 as ::core::ffi::c_int;
        msg.fd = STDOUT_FILENO;
        msg.flags = 0 as ::core::ffi::c_int;
        proc_send(
            (*c).peer,
            msgtype::MSG_WRITE_OPEN,
            -1 as ::core::ffi::c_int,
            &raw mut msg as *const ::core::ffi::c_void,
            ::core::mem::size_of::<msg_write_open>(),
        );
    } else {
        evbuffer_add_vprintf((*cf).buffer, fmt, ap.clone());
        file_push(cf);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_print_buffer(
    mut c: *mut client,
    mut data: *mut ::core::ffi::c_void,
    mut size: size_t,
) {
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut msg: msg_write_open = msg_write_open {
        stream: 0,
        fd: 0,
        flags: 0,
    };
    if file_can_print(c) == 0 {
        return;
    }
    find.stream = 1 as ::core::ffi::c_int;
    cf = client_files_RB_FIND(
        &raw mut (*c).files as *mut client_files,
        &raw mut find,
    );
    if cf.is_null() {
        cf = file_create_with_client(c, 1 as ::core::ffi::c_int, None, NULL);
        (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
        evbuffer_add((*cf).buffer, data, size);
        msg.stream = 1 as ::core::ffi::c_int;
        msg.fd = STDOUT_FILENO;
        msg.flags = 0 as ::core::ffi::c_int;
        proc_send(
            (*c).peer,
            msgtype::MSG_WRITE_OPEN,
            -1 as ::core::ffi::c_int,
            &raw mut msg as *const ::core::ffi::c_void,
            ::core::mem::size_of::<msg_write_open>(),
        );
    } else {
        evbuffer_add((*cf).buffer, data, size);
        file_push(cf);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_error(
    mut c: *mut client,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut msg: msg_write_open = msg_write_open {
        stream: 0,
        fd: 0,
        flags: 0,
    };
    let mut ap: ::core::ffi::VaList;
    if file_can_print(c) == 0 {
        return;
    }
    ap = c2rust_args.clone();
    find.stream = 2 as ::core::ffi::c_int;
    cf = client_files_RB_FIND(
        &raw mut (*c).files as *mut client_files,
        &raw mut find,
    );
    if cf.is_null() {
        cf = file_create_with_client(c, 2 as ::core::ffi::c_int, None, NULL);
        (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
        evbuffer_add_vprintf((*cf).buffer, fmt, ap.clone());
        msg.stream = 2 as ::core::ffi::c_int;
        msg.fd = STDERR_FILENO;
        msg.flags = 0 as ::core::ffi::c_int;
        proc_send(
            (*c).peer,
            msgtype::MSG_WRITE_OPEN,
            -1 as ::core::ffi::c_int,
            &raw mut msg as *const ::core::ffi::c_void,
            ::core::mem::size_of::<msg_write_open>(),
        );
    } else {
        evbuffer_add_vprintf((*cf).buffer, fmt, ap.clone());
        file_push(cf);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write(
    mut c: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut flags: ::core::ffi::c_int,
    mut bdata: *const ::core::ffi::c_void,
    mut bsize: size_t,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) {
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut msg: *mut msg_write_open = ::core::ptr::null_mut::<msg_write_open>();
    let mut msglen: size_t = 0;
    let mut fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let c2rust_fresh0 = file_next_stream;
    file_next_stream += 1;
    let mut stream: u_int = c2rust_fresh0 as u_int;
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut mode: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    '_done: {
        if strcmp(path, b"-\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            cf = file_create_with_client(c, stream as ::core::ffi::c_int, cb, cbdata);
            (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
            fd = STDOUT_FILENO;
            if c.is_null() || (*c).flags & CLIENT_ATTACHED as uint64_t != 0
                || (*c).flags & CLIENT_CONTROL as uint64_t != 0
            {
                (*cf).error = EBADF;
                break '_done;
            }
        } else {
            cf = file_create_with_client(c, stream as ::core::ffi::c_int, cb, cbdata);
            (*cf).path = file_get_path(c, path);
            if c.is_null() || (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
                if flags & O_APPEND != 0 {
                    mode = b"ab\0".as_ptr() as *const ::core::ffi::c_char;
                } else {
                    mode = b"wb\0".as_ptr() as *const ::core::ffi::c_char;
                }
                f = fopen((*cf).path, mode);
                if f.is_null() {
                    (*cf).error = *__errno_location();
                    break '_done;
                } else if fwrite(bdata, 1 as size_t, bsize, f) != bsize {
                    fclose(f);
                    (*cf).error = EIO;
                    break '_done;
                } else {
                    fclose(f);
                    break '_done;
                }
            }
        }
        evbuffer_add((*cf).buffer, bdata, bsize);
        msglen = strlen((*cf).path)
            .wrapping_add(1 as size_t)
            .wrapping_add(::core::mem::size_of::<msg_write_open>());
        if msglen > (MAX_IMSGSIZE as usize).wrapping_sub(IMSG_HEADER_SIZE) {
            (*cf).error = E2BIG;
        } else {
            msg = xmalloc(msglen) as *mut msg_write_open;
            (*msg).stream = (*cf).stream;
            (*msg).fd = fd;
            (*msg).flags = flags;
            memcpy(
                msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
                (*cf).path as *const ::core::ffi::c_void,
                msglen.wrapping_sub(::core::mem::size_of::<msg_write_open>()),
            );
            if proc_send(
                (*cf).peer,
                msgtype::MSG_WRITE_OPEN,
                -1 as ::core::ffi::c_int,
                msg as *const ::core::ffi::c_void,
                msglen,
            ) != 0 as ::core::ffi::c_int
            {
                free(msg as *mut ::core::ffi::c_void);
                (*cf).error = EINVAL;
            } else {
                free(msg as *mut ::core::ffi::c_void);
                return;
            }
        }
    }
    file_fire_done(cf);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_read(
    mut c: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) -> *mut client_file {
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut msg: *mut msg_read_open = ::core::ptr::null_mut::<msg_read_open>();
    let mut msglen: size_t = 0;
    let mut fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let c2rust_fresh1 = file_next_stream;
    file_next_stream += 1;
    let mut stream: u_int = c2rust_fresh1 as u_int;
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut size: size_t = 0;
    let mut buffer: [::core::ffi::c_char; 8192] = [0; 8192];
    '_done: {
        if strcmp(path, b"-\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            cf = file_create_with_client(c, stream as ::core::ffi::c_int, cb, cbdata);
            (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
            fd = STDIN_FILENO;
            if c.is_null() || (*c).flags & CLIENT_ATTACHED as uint64_t != 0
                || (*c).flags & CLIENT_CONTROL as uint64_t != 0
            {
                (*cf).error = EBADF;
                break '_done;
            }
        } else {
            cf = file_create_with_client(c, stream as ::core::ffi::c_int, cb, cbdata);
            (*cf).path = file_get_path(c, path);
            if c.is_null() || (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
                f = fopen((*cf).path, b"rb\0".as_ptr() as *const ::core::ffi::c_char);
                if f.is_null() {
                    (*cf).error = *__errno_location();
                    break '_done;
                } else {
                    loop {
                        size = fread(
                            &raw mut buffer as *mut ::core::ffi::c_char
                                as *mut ::core::ffi::c_void,
                            1 as size_t,
                            ::core::mem::size_of::<[::core::ffi::c_char; 8192]>(),
                            f,
                        ) as size_t;
                        if ferror(f) != 0 {
                            (*cf).error = *__errno_location();
                            break '_done;
                        } else if evbuffer_add(
                            (*cf).buffer,
                            &raw mut buffer as *mut ::core::ffi::c_char
                                as *const ::core::ffi::c_void,
                            size,
                        ) != 0 as ::core::ffi::c_int
                        {
                            (*cf).error = ENOMEM;
                            break '_done;
                        } else if size
                            != ::core::mem::size_of::<[::core::ffi::c_char; 8192]>()
                        {
                            break;
                        }
                    }
                    if ferror(f) != 0 {
                        (*cf).error = EIO;
                        break '_done;
                    } else {
                        break '_done;
                    }
                }
            }
        }
        msglen = strlen((*cf).path)
            .wrapping_add(1 as size_t)
            .wrapping_add(::core::mem::size_of::<msg_read_open>());
        if msglen > (MAX_IMSGSIZE as usize).wrapping_sub(IMSG_HEADER_SIZE) {
            (*cf).error = E2BIG;
        } else {
            msg = xmalloc(msglen) as *mut msg_read_open;
            (*msg).stream = (*cf).stream;
            (*msg).fd = fd;
            memcpy(
                msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
                (*cf).path as *const ::core::ffi::c_void,
                msglen.wrapping_sub(::core::mem::size_of::<msg_read_open>()),
            );
            if proc_send(
                (*cf).peer,
                msgtype::MSG_READ_OPEN,
                -1 as ::core::ffi::c_int,
                msg as *const ::core::ffi::c_void,
                msglen,
            ) != 0 as ::core::ffi::c_int
            {
                free(msg as *mut ::core::ffi::c_void);
                (*cf).error = EINVAL;
            } else {
                free(msg as *mut ::core::ffi::c_void);
                return cf;
            }
        }
    }
    if !f.is_null() {
        fclose(f);
    }
    file_fire_done(cf);
    return ::core::ptr::null_mut::<client_file>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_cancel(mut cf: *mut client_file) {
    let mut msg: msg_read_cancel = msg_read_cancel { stream: 0 };
    log_debug(
        b"read cancel file %d\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
    );
    if (*cf).closed != 0 {
        return;
    }
    (*cf).closed = 1 as ::core::ffi::c_int;
    msg.stream = (*cf).stream;
    proc_send(
        (*cf).peer,
        msgtype::MSG_READ_CANCEL,
        -1 as ::core::ffi::c_int,
        &raw mut msg as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_read_cancel>(),
    );
}
unsafe extern "C" fn file_push_cb(
    _fd: ::core::ffi::c_int,
    _events: ::core::ffi::c_short,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut cf: *mut client_file = arg as *mut client_file;
    if (*cf).c.is_null() || !(*(*cf).c).flags & CLIENT_DEAD as uint64_t != 0 {
        file_push(cf);
    }
    file_free(cf);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_push(mut cf: *mut client_file) {
    let mut msg: *mut msg_write_data = ::core::ptr::null_mut::<msg_write_data>();
    let mut msglen: size_t = 0;
    let mut sent: size_t = 0;
    let mut left: size_t = 0;
    let mut close_0: msg_write_close = msg_write_close { stream: 0 };
    msg = xmalloc(::core::mem::size_of::<msg_write_data>()) as *mut msg_write_data;
    left = evbuffer_get_length((*cf).buffer as *const evbuffer);
    while left != 0 as size_t {
        sent = left;
        if sent
            > (MAX_IMSGSIZE as usize)
                .wrapping_sub(IMSG_HEADER_SIZE)
                .wrapping_sub(::core::mem::size_of::<msg_write_data>())
        {
            sent = (MAX_IMSGSIZE as usize)
                .wrapping_sub(IMSG_HEADER_SIZE)
                .wrapping_sub(::core::mem::size_of::<msg_write_data>()) as size_t;
        }
        msglen = ::core::mem::size_of::<msg_write_data>().wrapping_add(sent) as size_t;
        msg = xrealloc(msg as *mut ::core::ffi::c_void, msglen) as *mut msg_write_data;
        (*msg).stream = (*cf).stream;
        memcpy(
            msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
            evbuffer_pullup((*cf).buffer, -1 as ssize_t) as *const ::core::ffi::c_void,
            sent,
        );
        if proc_send(
            (*cf).peer,
            msgtype::MSG_WRITE,
            -1 as ::core::ffi::c_int,
            msg as *const ::core::ffi::c_void,
            msglen,
        ) != 0 as ::core::ffi::c_int
        {
            break;
        }
        evbuffer_drain((*cf).buffer, sent);
        left = evbuffer_get_length((*cf).buffer as *const evbuffer);
        log_debug(
            b"file %d sent %zu, left %zu\0".as_ptr() as *const ::core::ffi::c_char,
            (*cf).stream,
            sent,
            left,
        );
    }
    if left != 0 as size_t {
        (*cf).references += 1;
        event_once(
            -1 as ::core::ffi::c_int,
            EV_TIMEOUT as ::core::ffi::c_short,
            Some(
                file_push_cb
                    as unsafe extern "C" fn(
                        ::core::ffi::c_int,
                        ::core::ffi::c_short,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
            cf as *mut ::core::ffi::c_void,
            ::core::ptr::null::<timeval>(),
        );
    } else if (*cf).stream > 2 as ::core::ffi::c_int {
        close_0.stream = (*cf).stream;
        proc_send(
            (*cf).peer,
            msgtype::MSG_WRITE_CLOSE,
            -1 as ::core::ffi::c_int,
            &raw mut close_0 as *const ::core::ffi::c_void,
            ::core::mem::size_of::<msg_write_close>(),
        );
        if (*cf).c.is_null()
            || !(*(*cf).c).flags as ::core::ffi::c_ulonglong & CLIENT_WRITE_ACK != 0
        {
            file_fire_done(cf);
        }
    }
    free(msg as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write_left(
    mut files: *mut client_files,
) -> ::core::ffi::c_int {
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut left: size_t = 0;
    let mut waiting: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    cf = client_files_RB_MINMAX(files, RB_NEGINF);
    while !cf.is_null() {
        if !(*cf).event.is_null() {
            left = evbuffer_get_length(bufferevent_get_output((*cf).event) as *const evbuffer);
            if left != 0 as size_t {
                waiting += 1;
                log_debug(
                    b"file %u %zu bytes left\0".as_ptr() as *const ::core::ffi::c_char,
                    (*cf).stream,
                    left,
                );
            }
        }
        cf = client_files_RB_NEXT(cf);
    }
    return (waiting != 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn file_write_finished(mut cf: *mut client_file) {
    let mut msg: msg_write_done = msg_write_done {
        stream: 0,
        error: 0,
    };
    if !(*cf).event.is_null() {
        bufferevent_free((*cf).event);
        (*cf).event = ::core::ptr::null_mut::<bufferevent>();
    }
    if (*cf).fd != -1 as ::core::ffi::c_int {
        if close((*cf).fd) != 0 as ::core::ffi::c_int
            && (*cf).error == 0 as ::core::ffi::c_int
        {
            (*cf).error = *__errno_location();
        }
        (*cf).fd = -1 as ::core::ffi::c_int;
    }
    msg.stream = (*cf).stream;
    msg.error = (*cf).error;
    proc_send(
        (*cf).peer,
        msgtype::MSG_WRITE_DONE,
        -1 as ::core::ffi::c_int,
        &raw mut msg as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_write_done>(),
    );
    if (*cf).cb.is_some() {
        (*cf)
            .cb
            .expect(
                "non-null function pointer",
            )(
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null::<::core::ffi::c_char>(),
            0 as ::core::ffi::c_int,
            -1 as ::core::ffi::c_int,
            ::core::ptr::null_mut::<evbuffer>(),
            (*cf).data,
        );
    }
    file_free(cf);
}
unsafe extern "C" fn file_write_error_callback(
    _bev: *mut bufferevent,
    mut what: ::core::ffi::c_short,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut cf: *mut client_file = arg as *mut client_file;
    let mut error: ::core::ffi::c_int = 0;
    if what as ::core::ffi::c_int & EVBUFFER_ERROR != 0 {
        error = *__errno_location();
    } else {
        error = EIO;
    }
    if error == 0 as ::core::ffi::c_int {
        error = EIO;
    }
    log_debug(
        b"write error file %d\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
    );
    (*cf).error = error;
    bufferevent_free((*cf).event);
    (*cf).event = ::core::ptr::null_mut::<bufferevent>();
    close((*cf).fd);
    (*cf).fd = -1 as ::core::ffi::c_int;
    if (*cf).closed != 0 {
        file_write_finished(cf);
    } else if (*cf).cb.is_some() {
        (*cf)
            .cb
            .expect(
                "non-null function pointer",
            )(
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null::<::core::ffi::c_char>(),
            0 as ::core::ffi::c_int,
            -1 as ::core::ffi::c_int,
            ::core::ptr::null_mut::<evbuffer>(),
            (*cf).data,
        );
    }
}
unsafe extern "C" fn file_write_callback(
    _bev: *mut bufferevent,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut cf: *mut client_file = arg as *mut client_file;
    log_debug(
        b"write check file %d\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
    );
    if (*cf).closed != 0
        && evbuffer_get_length(bufferevent_get_output((*cf).event) as *const evbuffer) == 0 as size_t
    {
        file_write_finished(cf);
    } else if (*cf).cb.is_some() {
        (*cf)
            .cb
            .expect(
                "non-null function pointer",
            )(
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null::<::core::ffi::c_char>(),
            0 as ::core::ffi::c_int,
            -1 as ::core::ffi::c_int,
            ::core::ptr::null_mut::<evbuffer>(),
            (*cf).data,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write_open(
    mut files: *mut client_files,
    mut peer: *mut tmuxpeer,
    mut imsg: *mut imsg,
    mut allow_streams: ::core::ffi::c_int,
    mut close_received: ::core::ffi::c_int,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) {
    let mut msg: *mut msg_write_open = (*imsg).data as *mut msg_write_open;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut path: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut reply: msg_write_ready = msg_write_ready {
        stream: 0,
        error: 0,
    };
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let flags: ::core::ffi::c_int = O_NONBLOCK | O_WRONLY | O_CREAT;
    let mut error: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if msglen < ::core::mem::size_of::<msg_write_open>() {
        fatalx(b"bad MSG_WRITE_OPEN size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if msglen == ::core::mem::size_of::<msg_write_open>() {
        path = b"-\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        path = msg.offset(1 as ::core::ffi::c_int as isize)
            as *const ::core::ffi::c_char;
    }
    log_debug(
        b"open write file %d %s\0".as_ptr() as *const ::core::ffi::c_char,
        (*msg).stream,
        path,
    );
    find.stream = (*msg).stream;
    if !client_files_RB_FIND(files, &raw mut find).is_null() {
        error = EBADF;
    } else {
        cf = file_create_with_peer(peer, files, (*msg).stream, cb, cbdata);
        if (*cf).closed != 0 {
            error = EBADF;
        } else {
            (*cf).fd = -1 as ::core::ffi::c_int;
            if (*msg).fd == -1 as ::core::ffi::c_int {
                (*cf).fd = open(path, (*msg).flags | flags, 0o644 as ::core::ffi::c_int);
            } else if allow_streams != 0 {
                if (*msg).fd != STDOUT_FILENO && (*msg).fd != STDERR_FILENO {
                    *__errno_location() = EBADF;
                } else {
                    (*cf).fd = dup((*msg).fd);
                    if close_received != 0 {
                        close((*msg).fd);
                    }
                }
            } else {
                *__errno_location() = EBADF;
            }
            if (*cf).fd == -1 as ::core::ffi::c_int {
                error = *__errno_location();
            } else {
                (*cf).event = bufferevent_new(
                    (*cf).fd,
                    None,
                    Some(
                        file_write_callback
                            as unsafe extern "C" fn(
                                *mut bufferevent,
                                *mut ::core::ffi::c_void,
                            ) -> (),
                    ),
                    Some(
                        file_write_error_callback
                            as unsafe extern "C" fn(
                                *mut bufferevent,
                                ::core::ffi::c_short,
                                *mut ::core::ffi::c_void,
                            ) -> (),
                    ),
                    cf as *mut ::core::ffi::c_void,
                );
                if (*cf).event.is_null() {
                    fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
                }
                bufferevent_enable((*cf).event, EV_WRITE as ::core::ffi::c_short);
            }
        }
    }
    reply.stream = (*msg).stream;
    reply.error = error;
    proc_send(
        peer,
        msgtype::MSG_WRITE_READY,
        -1 as ::core::ffi::c_int,
        &raw mut reply as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_write_ready>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write_data(
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) {
    let mut msg: *mut msg_write_data = (*imsg).data as *mut msg_write_data;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut size: size_t = msglen.wrapping_sub(::core::mem::size_of::<msg_write_data>());
    if msglen < ::core::mem::size_of::<msg_write_data>() {
        fatalx(b"bad MSG_WRITE size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        fatalx(b"unknown stream number\0".as_ptr() as *const ::core::ffi::c_char);
    }
    log_debug(
        b"write %zu to file %d\0".as_ptr() as *const ::core::ffi::c_char,
        size,
        (*cf).stream,
    );
    if !(*cf).event.is_null() {
        bufferevent_write(
            (*cf).event,
            msg.offset(1 as ::core::ffi::c_int as isize) as *const ::core::ffi::c_void,
            size,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write_close(
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) {
    let mut msg: *mut msg_write_close = (*imsg).data as *mut msg_write_close;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    if msglen != ::core::mem::size_of::<msg_write_close>() {
        fatalx(b"bad MSG_WRITE_CLOSE size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        fatalx(b"unknown stream number\0".as_ptr() as *const ::core::ffi::c_char);
    }
    log_debug(b"close file %d\0".as_ptr() as *const ::core::ffi::c_char, (*cf).stream);
    (*cf).closed = 1 as ::core::ffi::c_int;
    if (*cf).event.is_null()
        || evbuffer_get_length(bufferevent_get_output((*cf).event) as *const evbuffer) == 0 as size_t
    {
        file_write_finished(cf);
    }
}
unsafe extern "C" fn file_read_error_callback(
    _bev: *mut bufferevent,
    mut what: ::core::ffi::c_short,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut cf: *mut client_file = arg as *mut client_file;
    let mut msg: msg_read_done = msg_read_done {
        stream: 0,
        error: 0,
    };
    log_debug(
        b"read error file %d\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
    );
    msg.stream = (*cf).stream;
    msg.error = if what as ::core::ffi::c_int & EVBUFFER_ERROR != 0 {
        EIO
    } else {
        0 as ::core::ffi::c_int
    };
    proc_send(
        (*cf).peer,
        msgtype::MSG_READ_DONE,
        -1 as ::core::ffi::c_int,
        &raw mut msg as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_read_done>(),
    );
    bufferevent_free((*cf).event);
    close((*cf).fd);
    client_files_RB_REMOVE((*cf).tree, cf);
    file_free(cf);
}
unsafe extern "C" fn file_read_callback(
    _bev: *mut bufferevent,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut cf: *mut client_file = arg as *mut client_file;
    let mut bdata: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<
        ::core::ffi::c_void,
    >();
    let mut bsize: size_t = 0;
    let mut msg: *mut msg_read_data = ::core::ptr::null_mut::<msg_read_data>();
    let mut msglen: size_t = 0;
    msg = xmalloc(::core::mem::size_of::<msg_read_data>()) as *mut msg_read_data;
    loop {
        bdata = evbuffer_pullup(bufferevent_get_input((*cf).event), -1 as ssize_t)
            as *mut ::core::ffi::c_void;
        bsize = evbuffer_get_length(bufferevent_get_input((*cf).event) as *const evbuffer);
        if bsize == 0 as size_t {
            break;
        }
        if bsize
            > (MAX_IMSGSIZE as usize)
                .wrapping_sub(IMSG_HEADER_SIZE)
                .wrapping_sub(::core::mem::size_of::<msg_read_data>())
        {
            bsize = (MAX_IMSGSIZE as usize)
                .wrapping_sub(IMSG_HEADER_SIZE)
                .wrapping_sub(::core::mem::size_of::<msg_read_data>()) as size_t;
        }
        log_debug(
            b"read %zu from file %d\0".as_ptr() as *const ::core::ffi::c_char,
            bsize,
            (*cf).stream,
        );
        msglen = ::core::mem::size_of::<msg_read_data>().wrapping_add(bsize) as size_t;
        msg = xrealloc(msg as *mut ::core::ffi::c_void, msglen) as *mut msg_read_data;
        (*msg).stream = (*cf).stream;
        memcpy(
            msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
            bdata,
            bsize,
        );
        proc_send(
            (*cf).peer,
            msgtype::MSG_READ,
            -1 as ::core::ffi::c_int,
            msg as *const ::core::ffi::c_void,
            msglen,
        );
        evbuffer_drain(bufferevent_get_input((*cf).event), bsize);
    }
    free(msg as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_read_open(
    mut files: *mut client_files,
    mut peer: *mut tmuxpeer,
    mut imsg: *mut imsg,
    mut allow_streams: ::core::ffi::c_int,
    mut close_received: ::core::ffi::c_int,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) {
    let mut msg: *mut msg_read_open = (*imsg).data as *mut msg_read_open;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut path: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut reply: msg_read_done = msg_read_done {
        stream: 0,
        error: 0,
    };
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let flags: ::core::ffi::c_int = O_NONBLOCK | O_RDONLY;
    let mut error: ::core::ffi::c_int = 0;
    if msglen < ::core::mem::size_of::<msg_read_open>() {
        fatalx(b"bad MSG_READ_OPEN size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if msglen == ::core::mem::size_of::<msg_read_open>() {
        path = b"-\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        path = msg.offset(1 as ::core::ffi::c_int as isize)
            as *const ::core::ffi::c_char;
    }
    log_debug(
        b"open read file %d %s\0".as_ptr() as *const ::core::ffi::c_char,
        (*msg).stream,
        path,
    );
    find.stream = (*msg).stream;
    if !client_files_RB_FIND(files, &raw mut find).is_null() {
        error = EBADF;
    } else {
        cf = file_create_with_peer(peer, files, (*msg).stream, cb, cbdata);
        if (*cf).closed != 0 {
            error = EBADF;
        } else {
            (*cf).fd = -1 as ::core::ffi::c_int;
            if (*msg).fd == -1 as ::core::ffi::c_int {
                (*cf).fd = open(path, flags);
            } else if allow_streams != 0 {
                if (*msg).fd != STDIN_FILENO {
                    *__errno_location() = EBADF;
                } else {
                    (*cf).fd = dup((*msg).fd);
                    if close_received != 0 {
                        close((*msg).fd);
                    }
                }
            } else {
                *__errno_location() = EBADF;
            }
            if (*cf).fd == -1 as ::core::ffi::c_int {
                error = *__errno_location();
            } else {
                (*cf).event = bufferevent_new(
                    (*cf).fd,
                    Some(
                        file_read_callback
                            as unsafe extern "C" fn(
                                *mut bufferevent,
                                *mut ::core::ffi::c_void,
                            ) -> (),
                    ),
                    None,
                    Some(
                        file_read_error_callback
                            as unsafe extern "C" fn(
                                *mut bufferevent,
                                ::core::ffi::c_short,
                                *mut ::core::ffi::c_void,
                            ) -> (),
                    ),
                    cf as *mut ::core::ffi::c_void,
                );
                if (*cf).event.is_null() {
                    fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
                }
                bufferevent_enable((*cf).event, EV_READ as ::core::ffi::c_short);
                return;
            }
        }
    }
    reply.stream = (*msg).stream;
    reply.error = error;
    proc_send(
        peer,
        msgtype::MSG_READ_DONE,
        -1 as ::core::ffi::c_int,
        &raw mut reply as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_read_done>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_read_cancel(
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) {
    let mut msg: *mut msg_read_cancel = (*imsg).data as *mut msg_read_cancel;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    if msglen != ::core::mem::size_of::<msg_read_cancel>() {
        fatalx(b"bad MSG_READ_CANCEL size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        fatalx(b"unknown stream number\0".as_ptr() as *const ::core::ffi::c_char);
    }
    log_debug(b"cancel file %d\0".as_ptr() as *const ::core::ffi::c_char, (*cf).stream);
    file_read_error_callback(
        ::core::ptr::null_mut::<bufferevent>(),
        0 as ::core::ffi::c_short,
        cf as *mut ::core::ffi::c_void,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write_ready(
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut msg: *mut msg_write_ready = (*imsg).data as *mut msg_write_ready;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    if msglen != ::core::mem::size_of::<msg_write_ready>() {
        return -1 as ::core::ffi::c_int;
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if (*msg).error != 0 as ::core::ffi::c_int {
        (*cf).error = (*msg).error;
        file_fire_done(cf);
    } else {
        file_push(cf);
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write_done(
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut msg: *mut msg_write_done = (*imsg).data as *mut msg_write_done;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    if msglen != ::core::mem::size_of::<msg_write_done>() {
        return -1 as ::core::ffi::c_int;
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if (*cf).c.is_null()
        || !(*(*cf).c).flags as ::core::ffi::c_ulonglong & CLIENT_WRITE_ACK != 0
    {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"file %d write done\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
    );
    (*cf).error = (*msg).error;
    file_fire_done(cf);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_read_data(
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut msg: *mut msg_read_data = (*imsg).data as *mut msg_read_data;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut bdata: *mut ::core::ffi::c_void = msg
        .offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void;
    let mut bsize: size_t = msglen.wrapping_sub(::core::mem::size_of::<msg_read_data>());
    if msglen < ::core::mem::size_of::<msg_read_data>() {
        return -1 as ::core::ffi::c_int;
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"file %d read %zu bytes\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
        bsize,
    );
    if (*cf).error == 0 as ::core::ffi::c_int && (*cf).closed == 0 {
        if evbuffer_add((*cf).buffer, bdata, bsize) != 0 as ::core::ffi::c_int {
            (*cf).error = ENOMEM;
            file_fire_done(cf);
        } else {
            file_fire_read(cf);
        }
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_read_done(
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut msg: *mut msg_read_done = (*imsg).data as *mut msg_read_done;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file {
        c: ::core::ptr::null_mut::<client>(),
        peer: ::core::ptr::null_mut::<tmuxpeer>(),
        tree: ::core::ptr::null_mut::<client_files>(),
        references: 0,
        stream: 0,
        path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        buffer: ::core::ptr::null_mut::<evbuffer>(),
        event: ::core::ptr::null_mut::<bufferevent>(),
        fd: 0,
        error: 0,
        closed: 0,
        cb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        entry: C2Rust_Unnamed_12 {
            rbe_left: ::core::ptr::null_mut::<client_file>(),
            rbe_right: ::core::ptr::null_mut::<client_file>(),
            rbe_parent: ::core::ptr::null_mut::<client_file>(),
            rbe_color: 0,
        },
    };
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    if msglen != ::core::mem::size_of::<msg_read_done>() {
        return -1 as ::core::ffi::c_int;
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"file %d read done\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
    );
    (*cf).error = (*msg).error;
    file_fire_done(cf);
    return 0 as ::core::ffi::c_int;
}
