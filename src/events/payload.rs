use crate::src::platform::libc_bindings::{free, strcmp};
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::tty::tty;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::ops::Bound;

pub use crate::src::command::arguments::args;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, winlinks, window, window_pane};
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;


unsafe extern "C" {
    #[link_name = "soma_evbuffer_new"]
    unsafe fn evbuffer_new() -> *mut evbuffer;
    #[link_name = "soma_evbuffer_free"]
    unsafe fn evbuffer_free(buf: *mut evbuffer);
    #[link_name = "soma_evbuffer_get_length"]
    unsafe fn evbuffer_get_length(buf: *const evbuffer) -> size_t;
    #[link_name = "soma_evbuffer_add_printf"]
    unsafe fn evbuffer_add_printf(
        buf: *mut evbuffer,
        fmt: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_evbuffer_pullup"]
    unsafe fn evbuffer_pullup(
        buf: *mut evbuffer,
        size: ssize_t,
    ) -> *mut ::core::ffi::c_uchar;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xmemdup(
        _: *const ::core::ffi::c_void,
        _: size_t,
    ) -> *mut ::core::ffi::c_char;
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
    unsafe fn format_add(
        _: *mut format_tree,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn cmd_find_clear_state(_: *mut cmd_find_state, _: ::core::ffi::c_int);
    unsafe fn cmd_find_valid_state(_: *mut cmd_find_state) -> ::core::ffi::c_int;
    unsafe fn cmd_find_from_session(
        _: *mut cmd_find_state,
        _: *mut session,
        _: ::core::ffi::c_int,
    );
    unsafe fn cmd_find_from_winlink(
        _: *mut cmd_find_state,
        _: *mut winlink,
        _: ::core::ffi::c_int,
    );
    unsafe fn cmd_find_from_session_window(
        _: *mut cmd_find_state,
        _: *mut session,
        _: *mut window,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_find_from_winlink_pane(
        _: *mut cmd_find_state,
        _: *mut winlink,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    );
    unsafe fn cmd_find_from_pane(
        _: *mut cmd_find_state,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_find_from_nothing(
        _: *mut cmd_find_state,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn server_client_unref(_: *mut client);
    unsafe fn winlink_find_by_index(
        _: *mut winlinks,
        _: ::core::ffi::c_int,
    ) -> *mut winlink;
    unsafe fn window_has_pane(_: *mut window, _: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_add_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn window_remove_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn window_pane_add_ref(_: *mut window_pane, _: *const ::core::ffi::c_char);
    unsafe fn window_pane_remove_ref(_: *mut window_pane, _: *const ::core::ffi::c_char);
    unsafe fn session_alive(_: *mut session) -> ::core::ffi::c_int;
    unsafe fn session_add_ref(_: *mut session, _: *const ::core::ffi::c_char);
    unsafe fn session_remove_ref(_: *mut session, _: *const ::core::ffi::c_char);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::src::platform::libc_bindings::{
    size_t, ssize_t, time_t,
    timeval, u_char, u_int, u_short,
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
pub struct event_payload {
    pub items: event_payload_tree,
    pub target: cmd_find_state,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct event_payload_tree {
    pub rbh_root: *mut event_payload_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct event_payload_item {
    pub name: *mut ::core::ffi::c_char,
    pub r#type: event_payload_type,
    pub c2rust_unnamed: C2Rust_Unnamed_36,
    pub entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub rbe_left: *mut event_payload_item,
    pub rbe_right: *mut event_payload_item,
    pub rbe_parent: *mut event_payload_item,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_36 {
    pub string: *mut ::core::ffi::c_char,
    pub time: time_t,
    pub number: ::core::ffi::c_int,
    pub unsigned_number: u_int,
    pub client: *mut client,
    pub session: *mut session,
    pub window: *mut window,
    pub pane: *mut window_pane,
    pub pointer: C2Rust_Unnamed_37,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub ptr: *mut ::core::ffi::c_void,
    pub free_cb: event_payload_free_cb,
    pub print_cb: event_payload_print_cb,
}
pub type event_payload_print_cb = Option<
    unsafe extern "C" fn(*mut ::core::ffi::c_void, *mut evbuffer) -> (),
>;
pub type event_payload_free_cb = Option<
    unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
>;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct event_payload_type(pub ::core::ffi::c_uint);
impl event_payload_type {
    pub const EVENT_PAYLOAD_STRING: Self = Self(0);
    pub const EVENT_PAYLOAD_TIME: Self = Self(1);
    pub const EVENT_PAYLOAD_INT: Self = Self(2);
    pub const EVENT_PAYLOAD_UINT: Self = Self(3);
    pub const EVENT_PAYLOAD_CLIENT: Self = Self(4);
    pub const EVENT_PAYLOAD_SESSION: Self = Self(5);
    pub const EVENT_PAYLOAD_WINDOW: Self = Self(6);
    pub const EVENT_PAYLOAD_PANE: Self = Self(7);
    pub const EVENT_PAYLOAD_POINTER: Self = Self(8);
}
pub use crate::src::platform::libc_bindings::NULL;
pub const RB_BLACK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const RB_RED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;

#[derive(Clone, Copy)]
struct CStrKey(*const ::core::ffi::c_char);
impl PartialEq for CStrKey {
    fn eq(&self, other: &Self) -> bool {
        unsafe { strcmp(self.0, other.0) == 0 }
    }
}
impl Eq for CStrKey {}
impl Ord for CStrKey {
    fn cmp(&self, other: &Self) -> Ordering {
        unsafe { strcmp(self.0, other.0) }.cmp(&0)
    }
}
impl PartialOrd for CStrKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

static mut EVENT_PAYLOAD_TREES: BTreeMap<usize, BTreeMap<CStrKey, *mut event_payload_item>> =
    BTreeMap::new();
static mut EVENT_PAYLOAD_OWNER: BTreeMap<usize, usize> = BTreeMap::new();

unsafe extern "C" fn event_payload_tree_RB_NEXT(
    mut elm: *mut event_payload_item,
) -> *mut event_payload_item {
    let Some(head) = (*(&raw mut EVENT_PAYLOAD_OWNER)).get(&(elm as usize)).copied() else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut EVENT_PAYLOAD_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded(CStrKey((*elm).name)), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn event_payload_tree_RB_MINMAX(
    mut head: *mut event_payload_tree,
    mut val: ::core::ffi::c_int,
) -> *mut event_payload_item {
    let Some(tree) = (*(&raw mut EVENT_PAYLOAD_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn event_payload_tree_RB_REMOVE(
    mut head: *mut event_payload_tree,
    mut elm: *mut event_payload_item,
) -> *mut event_payload_item {
    (*(&raw mut EVENT_PAYLOAD_OWNER)).remove(&(elm as usize));
    let trees = &raw mut EVENT_PAYLOAD_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&CStrKey((*elm).name));
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn event_payload_tree_RB_INSERT(
    mut head: *mut event_payload_tree,
    mut elm: *mut event_payload_item,
) -> *mut event_payload_item {
    let tree = (*(&raw mut EVENT_PAYLOAD_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry(CStrKey((*elm).name)) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut EVENT_PAYLOAD_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<event_payload_item>();
}
unsafe extern "C" fn event_payload_tree_RB_FIND(
    mut head: *mut event_payload_tree,
    mut elm: *mut event_payload_item,
) -> *mut event_payload_item {
    return (*(&raw mut EVENT_PAYLOAD_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&CStrKey((*elm).name)))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn event_payload_find(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut event_payload_item {
    let mut find: event_payload_item = event_payload_item {
        name: name as *mut ::core::ffi::c_char,
        r#type: event_payload_type::EVENT_PAYLOAD_STRING,
        c2rust_unnamed: C2Rust_Unnamed_36 {
            string: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        },
        entry: C2Rust_Unnamed_35 {
            rbe_left: ::core::ptr::null_mut::<event_payload_item>(),
            rbe_right: ::core::ptr::null_mut::<event_payload_item>(),
            rbe_parent: ::core::ptr::null_mut::<event_payload_item>(),
            rbe_color: 0,
        },
    };
    return event_payload_tree_RB_FIND(&raw mut (*ep).items, &raw mut find);
}
unsafe extern "C" fn event_payload_free_target(mut ep: *mut event_payload) {
    let mut target: *mut cmd_find_state = &raw mut (*ep).target;
    if !(*target).s.is_null() {
        session_remove_ref(
            (*target).s,
            b"event_payload_free_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !(*target).w.is_null() {
        window_remove_ref(
            (*target).w,
            b"event_payload_free_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !(*target).wp.is_null() {
        window_pane_remove_ref(
            (*target).wp,
            b"event_payload_free_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    cmd_find_clear_state(target, 0 as ::core::ffi::c_int);
}
unsafe extern "C" fn event_payload_free_value(mut epi: *mut event_payload_item) {
    match (*epi).r#type {
        event_payload_type::EVENT_PAYLOAD_STRING => {
            free((*epi).c2rust_unnamed.string as *mut ::core::ffi::c_void);
        }
        event_payload_type::EVENT_PAYLOAD_CLIENT => {
            server_client_unref((*epi).c2rust_unnamed.client);
        }
        event_payload_type::EVENT_PAYLOAD_SESSION => {
            session_remove_ref(
                (*epi).c2rust_unnamed.session,
                b"event_payload_free_value\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        event_payload_type::EVENT_PAYLOAD_WINDOW => {
            window_remove_ref(
                (*epi).c2rust_unnamed.window,
                b"event_payload_free_value\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        event_payload_type::EVENT_PAYLOAD_PANE => {
            window_pane_remove_ref(
                (*epi).c2rust_unnamed.pane,
                b"event_payload_free_value\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        event_payload_type::EVENT_PAYLOAD_POINTER => {
            if (*epi).c2rust_unnamed.pointer.free_cb.is_some() {
                (*epi)
                    .c2rust_unnamed
                    .pointer
                    .free_cb
                    .expect(
                        "non-null function pointer",
                    )((*epi).c2rust_unnamed.pointer.ptr);
            }
        }
        event_payload_type::EVENT_PAYLOAD_INT
        | event_payload_type::EVENT_PAYLOAD_UINT
        | event_payload_type::EVENT_PAYLOAD_TIME
        | _ => {}
    };
}
unsafe extern "C" fn event_payload_set_item(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut new: *mut event_payload_item,
) {
    let mut old: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    (*new).name = xstrdup(name);
    old = event_payload_tree_RB_INSERT(&raw mut (*ep).items, new);
    if !old.is_null() {
        event_payload_tree_RB_REMOVE(&raw mut (*ep).items, old);
        event_payload_free_value(old);
        free((*old).name as *mut ::core::ffi::c_void);
        free(old as *mut ::core::ffi::c_void);
        event_payload_tree_RB_INSERT(&raw mut (*ep).items, new);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_create() -> *mut event_payload {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    ep = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload>())
        as *mut event_payload;
    (*ep).items.rbh_root = ::core::ptr::null_mut::<event_payload_item>();
    cmd_find_clear_state(&raw mut (*ep).target, 0 as ::core::ffi::c_int);
    return ep;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_free(mut ep: *mut event_payload) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    let mut epi1: *mut event_payload_item = ::core::ptr::null_mut::<
        event_payload_item,
    >();
    if !ep.is_null() {
        epi = event_payload_tree_RB_MINMAX(&raw mut (*ep).items, RB_NEGINF);
        while !epi.is_null()
            && {
                epi1 = event_payload_tree_RB_NEXT(epi);
                1 as ::core::ffi::c_int != 0
            }
        {
            event_payload_tree_RB_REMOVE(&raw mut (*ep).items, epi);
            event_payload_free_value(epi);
            free((*epi).name as *mut ::core::ffi::c_void);
            free(epi as *mut ::core::ffi::c_void);
            epi = epi1;
        }
        event_payload_free_target(ep);
        free(ep as *mut ::core::ffi::c_void);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_target(
    mut ep: *mut event_payload,
    mut fs: *mut cmd_find_state,
) {
    let mut target: *mut cmd_find_state = &raw mut (*ep).target;
    event_payload_free_target(ep);
    if !(*fs).s.is_null() {
        session_add_ref(
            (*fs).s,
            b"event_payload_set_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*target).s = (*fs).s;
    }
    if !(*fs).wl.is_null() {
        (*target).idx = (*(*fs).wl).idx;
        if (*target).s.is_null() {
            session_add_ref(
                (*(*fs).wl).session,
                b"event_payload_set_target\0".as_ptr() as *const ::core::ffi::c_char,
            );
            (*target).s = (*(*fs).wl).session as *mut session;
        }
    } else {
        (*target).idx = -1 as ::core::ffi::c_int;
    }
    if !(*fs).w.is_null() {
        window_add_ref(
            (*fs).w,
            b"event_payload_set_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*target).w = (*fs).w;
    } else if !(*fs).wl.is_null() {
        window_add_ref(
            (*(*fs).wl).window,
            b"event_payload_set_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*target).w = (*(*fs).wl).window;
    }
    if !(*fs).wp.is_null() {
        window_pane_add_ref(
            (*fs).wp,
            b"event_payload_set_target\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*target).wp = (*fs).wp;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_target(
    mut ep: *mut event_payload,
    mut fs: *mut cmd_find_state,
) -> ::core::ffi::c_int {
    let mut t: *mut cmd_find_state = &raw mut (*ep).target;
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut flags: ::core::ffi::c_int = (*fs).flags;
    if (*t).idx != -1 as ::core::ffi::c_int && !(*t).s.is_null() && !(*t).w.is_null()
        && session_alive((*t).s) != 0
    {
        wl = winlink_find_by_index(&raw mut (*(*t).s).windows, (*t).idx);
        if !wl.is_null() && (*wl).window != (*t).w {
            wl = ::core::ptr::null_mut::<winlink>();
        }
    }
    cmd_find_clear_state(fs, flags);
    (*fs).s = (*t).s;
    (*fs).w = (*t).w;
    (*fs).wp = (*t).wp;
    (*fs).wl = wl;
    (*fs).idx = if !wl.is_null() { (*wl).idx } else { -1 as ::core::ffi::c_int };
    if cmd_find_valid_state(fs) != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if !wl.is_null() && !(*t).wp.is_null() && window_has_pane((*wl).window, (*t).wp) != 0
    {
        cmd_find_from_winlink_pane(fs, wl, (*t).wp, flags);
        if cmd_find_valid_state(fs) != 0 {
            return 1 as ::core::ffi::c_int;
        }
    }
    if !(*t).wp.is_null()
        && cmd_find_from_pane(fs, (*t).wp, flags) == 0 as ::core::ffi::c_int
        && cmd_find_valid_state(fs) != 0
    {
        return 1 as ::core::ffi::c_int;
    }
    if !wl.is_null() {
        cmd_find_from_winlink(fs, wl, flags);
        if cmd_find_valid_state(fs) != 0 {
            return 1 as ::core::ffi::c_int;
        }
    }
    if !(*t).s.is_null() && !(*t).w.is_null() && session_alive((*t).s) != 0
        && cmd_find_from_session_window(fs, (*t).s, (*t).w, flags)
            == 0 as ::core::ffi::c_int && cmd_find_valid_state(fs) != 0
    {
        return 1 as ::core::ffi::c_int;
    }
    if !(*t).s.is_null() && session_alive((*t).s) != 0 {
        cmd_find_from_session(fs, (*t).s, flags);
        if cmd_find_valid_state(fs) != 0 {
            return 1 as ::core::ffi::c_int;
        }
    }
    if cmd_find_from_nothing(fs, flags) == 0 as ::core::ffi::c_int {
        return 1 as ::core::ffi::c_int;
    }
    cmd_find_clear_state(fs, flags);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_string(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    let mut ap: ::core::ffi::VaList;
    ap = c2rust_args.clone();
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_STRING;
    xvasprintf(&raw mut (*epi).c2rust_unnamed.string, fmt, ap.clone());
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_time(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut value: time_t,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_TIME;
    (*epi).c2rust_unnamed.time = value;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_int(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut value: ::core::ffi::c_int,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_INT;
    (*epi).c2rust_unnamed.number = value;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_uint(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut value: u_int,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_UINT;
    (*epi).c2rust_unnamed.unsigned_number = value;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_client(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut c: *mut client,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    (*c).references += 1;
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_CLIENT;
    (*epi).c2rust_unnamed.client = c;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_session(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut s: *mut session,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    session_add_ref(
        s,
        b"event_payload_set_session\0".as_ptr() as *const ::core::ffi::c_char,
    );
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_SESSION;
    (*epi).c2rust_unnamed.session = s;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_window(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut w: *mut window,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    window_add_ref(
        w,
        b"event_payload_set_window\0".as_ptr() as *const ::core::ffi::c_char,
    );
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_WINDOW;
    (*epi).c2rust_unnamed.window = w;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_pane(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut wp: *mut window_pane,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    window_pane_add_ref(
        wp,
        b"event_payload_set_pane\0".as_ptr() as *const ::core::ffi::c_char,
    );
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_PANE;
    (*epi).c2rust_unnamed.pane = wp;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_set_pointer(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut ptr: *mut ::core::ffi::c_void,
    mut free_cb: event_payload_free_cb,
    mut print_cb: event_payload_print_cb,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = xcalloc(1 as size_t, ::core::mem::size_of::<event_payload_item>())
        as *mut event_payload_item;
    (*epi).r#type = event_payload_type::EVENT_PAYLOAD_POINTER;
    (*epi).c2rust_unnamed.pointer.ptr = ptr;
    (*epi).c2rust_unnamed.pointer.free_cb = free_cb;
    (*epi).c2rust_unnamed.pointer.print_cb = print_cb;
    event_payload_set_item(ep, name, epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_string(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *const ::core::ffi::c_char {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_STRING.0 {
        return ::core::ptr::null::<::core::ffi::c_char>();
    }
    return (*epi).c2rust_unnamed.string;
}
unsafe extern "C" fn event_payload_add_item(
    mut epi: *mut event_payload_item,
    mut evb: *mut evbuffer,
) {
    match (*epi).r#type {
        event_payload_type::EVENT_PAYLOAD_STRING => {
            evbuffer_add_printf(
                evb,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                (*epi).c2rust_unnamed.string,
            );
        }
        event_payload_type::EVENT_PAYLOAD_TIME => {
            evbuffer_add_printf(
                evb,
                b"%lld\0".as_ptr() as *const ::core::ffi::c_char,
                (*epi).c2rust_unnamed.time as ::core::ffi::c_longlong,
            );
        }
        event_payload_type::EVENT_PAYLOAD_INT => {
            evbuffer_add_printf(
                evb,
                b"%d\0".as_ptr() as *const ::core::ffi::c_char,
                (*epi).c2rust_unnamed.number,
            );
        }
        event_payload_type::EVENT_PAYLOAD_UINT => {
            evbuffer_add_printf(
                evb,
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*epi).c2rust_unnamed.unsigned_number,
            );
        }
        event_payload_type::EVENT_PAYLOAD_CLIENT => {
            evbuffer_add_printf(
                evb,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                (*(*epi).c2rust_unnamed.client).name,
            );
        }
        event_payload_type::EVENT_PAYLOAD_SESSION => {
            evbuffer_add_printf(
                evb,
                b"$%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*(*epi).c2rust_unnamed.session).id,
            );
        }
        event_payload_type::EVENT_PAYLOAD_WINDOW => {
            evbuffer_add_printf(
                evb,
                b"@%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*(*epi).c2rust_unnamed.window).id,
            );
        }
        event_payload_type::EVENT_PAYLOAD_PANE => {
            evbuffer_add_printf(
                evb,
                b"%%%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*(*epi).c2rust_unnamed.pane).id,
            );
        }
        event_payload_type::EVENT_PAYLOAD_POINTER => {
            if (*epi).c2rust_unnamed.pointer.print_cb.is_some() {
                (*epi)
                    .c2rust_unnamed
                    .pointer
                    .print_cb
                    .expect(
                        "non-null function pointer",
                    )((*epi).c2rust_unnamed.pointer.ptr, evb);
            } else {
                evbuffer_add_printf(
                    evb,
                    b"%p\0".as_ptr() as *const ::core::ffi::c_char,
                    (*epi).c2rust_unnamed.pointer.ptr,
                );
            }
        }
        _ => {}
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_item_print(
    mut epi: *mut event_payload_item,
) -> *mut ::core::ffi::c_char {
    let mut evb: *mut evbuffer = ::core::ptr::null_mut::<evbuffer>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut size: size_t = 0;
    evb = evbuffer_new() as *mut evbuffer;
    if evb.is_null() {
        fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
    }
    event_payload_add_item(epi, evb);
    size = evbuffer_get_length(evb as *const evbuffer);
    if size != 0 as size_t {
        value = xmemdup(
            evbuffer_pullup(evb, -1 as ssize_t) as *const ::core::ffi::c_void,
            size,
        );
    } else {
        value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    evbuffer_free(evb);
    return value;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_print(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    return event_payload_item_print(epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_add_formats(
    mut ep: *mut event_payload,
    mut ft: *mut format_tree,
    mut prefix: *const ::core::ffi::c_char,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut key: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if prefix.is_null() {
        prefix = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    epi = event_payload_tree_RB_MINMAX(&raw mut (*ep).items, RB_NEGINF);
    while !epi.is_null() {
        key = (*epi).name;
        if *key as ::core::ffi::c_int != '_' as ::core::ffi::c_int {
            value = event_payload_item_print(epi);
            xasprintf(
                &raw mut name,
                b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                prefix,
                key,
            );
            format_add(ft, name, b"%s\0".as_ptr() as *const ::core::ffi::c_char, value);
            free(name as *mut ::core::ffi::c_void);
            free(value as *mut ::core::ffi::c_void);
            if (*epi).r#type.0 == event_payload_type::EVENT_PAYLOAD_SESSION.0 {
                xasprintf(
                    &raw mut name,
                    b"%s%s_name\0".as_ptr() as *const ::core::ffi::c_char,
                    prefix,
                    key,
                );
                format_add(
                    ft,
                    name,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    (*(*epi).c2rust_unnamed.session).name,
                );
                free(name as *mut ::core::ffi::c_void);
            } else if (*epi).r#type.0 == event_payload_type::EVENT_PAYLOAD_WINDOW.0 {
                xasprintf(
                    &raw mut name,
                    b"%s%s_name\0".as_ptr() as *const ::core::ffi::c_char,
                    prefix,
                    key,
                );
                format_add(
                    ft,
                    name,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    (*(*epi).c2rust_unnamed.window).name,
                );
                free(name as *mut ::core::ffi::c_void);
            }
        }
        epi = event_payload_tree_RB_NEXT(epi);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_first(
    mut ep: *mut event_payload,
) -> *mut event_payload_item {
    return event_payload_tree_RB_MINMAX(&raw mut (*ep).items, RB_NEGINF);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_next(
    mut epi: *mut event_payload_item,
) -> *mut event_payload_item {
    return event_payload_tree_RB_NEXT(epi);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_item_name(
    mut epi: *mut event_payload_item,
) -> *const ::core::ffi::c_char {
    return (*epi).name;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_item_type(
    mut epi: *mut event_payload_item,
) -> event_payload_type {
    return (*epi).r#type;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_log(
    mut ep: *mut event_payload,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    let mut evb: *mut evbuffer = ::core::ptr::null_mut::<evbuffer>();
    let mut ap: ::core::ffi::VaList;
    let mut prefix: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    ap = c2rust_args.clone();
    xvasprintf(&raw mut prefix, fmt, ap.clone());
    evb = evbuffer_new() as *mut evbuffer;
    if evb.is_null() {
        fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if !ep.is_null() {
        epi = event_payload_tree_RB_MINMAX(&raw mut (*ep).items, RB_NEGINF);
        while !epi.is_null() {
            if evbuffer_get_length(evb as *const evbuffer) != 0 as size_t {
                evbuffer_add_printf(evb, b", \0".as_ptr() as *const ::core::ffi::c_char);
            }
            evbuffer_add_printf(
                evb,
                b"%s=\0".as_ptr() as *const ::core::ffi::c_char,
                (*epi).name,
            );
            event_payload_add_item(epi, evb);
            epi = event_payload_tree_RB_NEXT(epi);
        }
    }
    log_debug(
        b"%s%.*s\0".as_ptr() as *const ::core::ffi::c_char,
        prefix,
        evbuffer_get_length(evb as *const evbuffer) as ::core::ffi::c_int,
        evbuffer_pullup(evb, -1 as ssize_t) as *mut ::core::ffi::c_char,
    );
    evbuffer_free(evb);
    free(prefix as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_time(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> time_t {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_TIME.0 {
        return 0 as time_t;
    }
    return (*epi).c2rust_unnamed.time;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_int(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut value: *mut ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_INT.0 {
        return -1 as ::core::ffi::c_int;
    }
    *value = (*epi).c2rust_unnamed.number;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_uint(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
    mut value: *mut u_int,
) -> ::core::ffi::c_int {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_UINT.0 {
        return -1 as ::core::ffi::c_int;
    }
    *value = (*epi).c2rust_unnamed.unsigned_number;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_client(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut client {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_CLIENT.0 {
        return ::core::ptr::null_mut::<client>();
    }
    return (*epi).c2rust_unnamed.client;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_session(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut session {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_SESSION.0 {
        return ::core::ptr::null_mut::<session>();
    }
    return (*epi).c2rust_unnamed.session;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_window(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut window {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_WINDOW.0 {
        return ::core::ptr::null_mut::<window>();
    }
    return (*epi).c2rust_unnamed.window;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_pane(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut window_pane {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_PANE.0 {
        return ::core::ptr::null_mut::<window_pane>();
    }
    return (*epi).c2rust_unnamed.pane;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn event_payload_get_pointer(
    mut ep: *mut event_payload,
    mut name: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_void {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    epi = event_payload_find(ep, name);
    if epi.is_null() || (*epi).r#type.0 != event_payload_type::EVENT_PAYLOAD_POINTER.0 {
        return NULL;
    }
    return (*epi).c2rust_unnamed.pointer.ptr;
}
