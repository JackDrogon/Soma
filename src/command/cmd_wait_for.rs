use crate::src::platform::libc_bindings::{free, strcmp};
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::tty::tty;
use std::cmp::Ordering;
use std::collections::BTreeMap;

pub use crate::src::command::arguments::args;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::command::cmd::{cmd, cmd_retval};
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, window_pane};
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;


pub use crate::src::events::payload::event_payload;
pub use crate::src::events::events_sink;

pub use crate::src::command::cmd::cmd_entry;
pub use crate::src::command::cmd::{cmd_entry_flag, cmd_find_type};
pub use crate::src::command::arguments::args_parse;

unsafe extern "C" {
    pub type event_payload_item;
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn format_true(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn format_create(
        _: *mut client,
        _: *mut cmdq_item,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> *mut format_tree;
    unsafe fn format_free(_: *mut format_tree);
    unsafe fn format_expand(
        _: *mut format_tree,
        _: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn event_payload_item_print(
        _: *mut event_payload_item,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn event_payload_add_formats(
        _: *mut event_payload,
        _: *mut format_tree,
        _: *const ::core::ffi::c_char,
    );
    unsafe fn event_payload_first(_: *mut event_payload) -> *mut event_payload_item;
    unsafe fn event_payload_next(_: *mut event_payload_item) -> *mut event_payload_item;
    unsafe fn event_payload_item_name(
        _: *mut event_payload_item,
    ) -> *const ::core::ffi::c_char;
    unsafe fn events_add_sink(
        _: *const ::core::ffi::c_char,
        _: events_cb,
        _: *mut ::core::ffi::c_void,
    ) -> *mut events_sink;
    unsafe fn events_remove_sink(_: *mut events_sink);
    unsafe fn hooks_valid_event_name(
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmdq_get_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_continue(_: *mut cmdq_item);
    unsafe fn cmdq_print(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::src::platform::libc_bindings::{
    size_t, timeval, u_char, u_int, u_short,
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
pub type events_cb = Option<
    unsafe extern "C" fn(
        *const ::core::ffi::c_char,
        *mut event_payload,
        *mut ::core::ffi::c_void,
    ) -> (),
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct wait_channel {
    pub name: *const ::core::ffi::c_char,
    pub locked: ::core::ffi::c_int,
    pub woken: ::core::ffi::c_int,
    pub waiters: C2Rust_Unnamed_38,
    pub lockers: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub tqh_first: *mut wait_item,
    pub tqh_last: *mut *mut wait_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct wait_item {
    pub item: *mut cmdq_item,
    pub entry: C2Rust_Unnamed_37,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub tqe_next: *mut wait_item,
    pub tqe_prev: *mut *mut wait_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_38 {
    pub tqh_first: *mut wait_item,
    pub tqh_last: *mut *mut wait_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct wait_event_item {
    pub item: *mut cmdq_item,
    pub sink: *mut events_sink,
    pub name: *mut ::core::ffi::c_char,
    pub filter: *mut ::core::ffi::c_char,
    pub verbose: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_39,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_39 {
    pub tqe_next: *mut wait_event_item,
    pub tqe_prev: *mut *mut wait_event_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_40 {
    pub tqh_first: *mut wait_event_item,
    pub tqh_last: *mut *mut wait_event_item,
}
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_wait_for_entry: cmd_entry = cmd_entry {
    name: b"wait-for\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"wait\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"EF:LSUlvw:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-ELSUlv] [-F format] [-w waiter] name\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_wait_for_exec as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
static mut wait_event_items: C2Rust_Unnamed_40 = C2Rust_Unnamed_40 {
    tqh_first: ::core::ptr::null_mut::<wait_event_item>(),
    tqh_last: ::core::ptr::null_mut::<*mut wait_event_item>(),
};

#[derive(Clone, Copy)]
struct WaitName(*const ::core::ffi::c_char);

impl PartialEq for WaitName {
    fn eq(&self, other: &Self) -> bool {
        unsafe { strcmp(self.0, other.0) == 0 }
    }
}

impl Eq for WaitName {}

impl Ord for WaitName {
    fn cmp(&self, other: &Self) -> Ordering {
        unsafe { strcmp(self.0, other.0) }.cmp(&0)
    }
}

impl PartialOrd for WaitName {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

static mut WAIT_CHANNELS: BTreeMap<WaitName, *mut wait_channel> = BTreeMap::new();
unsafe extern "C" fn cmd_wait_for_add(
    mut name: *const ::core::ffi::c_char,
) -> *mut wait_channel {
    let mut wc: *mut wait_channel = ::core::ptr::null_mut::<wait_channel>();
    wc = xmalloc(::core::mem::size_of::<wait_channel>()) as *mut wait_channel;
    (*wc).name = xstrdup(name);
    (*wc).locked = 0 as ::core::ffi::c_int;
    (*wc).woken = 0 as ::core::ffi::c_int;
    (*wc).waiters.tqh_first = ::core::ptr::null_mut::<wait_item>();
    (*wc).waiters.tqh_last = &raw mut (*wc).waiters.tqh_first;
    (*wc).lockers.tqh_first = ::core::ptr::null_mut::<wait_item>();
    (*wc).lockers.tqh_last = &raw mut (*wc).lockers.tqh_first;
    let _ = (*(&raw mut WAIT_CHANNELS)).insert(WaitName((*wc).name), wc);
    log_debug(
        b"add wait channel %s\0".as_ptr() as *const ::core::ffi::c_char,
        (*wc).name,
    );
    return wc;
}
unsafe extern "C" fn cmd_wait_for_remove(mut wc: *mut wait_channel) {
    if (*wc).locked != 0 {
        return;
    }
    if !(*wc).waiters.tqh_first.is_null() || (*wc).woken == 0 {
        return;
    }
    log_debug(
        b"remove wait channel %s\0".as_ptr() as *const ::core::ffi::c_char,
        (*wc).name,
    );
    let _ = (*(&raw mut WAIT_CHANNELS)).remove(&WaitName((*wc).name));
    free((*wc).name as *mut ::core::ffi::c_void);
    free(wc as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_wait_for_remove_empty(mut wc: *mut wait_channel) {
    if (*wc).locked != 0 || (*wc).woken != 0 {
        return;
    }
    if !(*wc).waiters.tqh_first.is_null() || !(*wc).lockers.tqh_first.is_null() {
        return;
    }
    log_debug(
        b"remove empty wait channel %s\0".as_ptr() as *const ::core::ffi::c_char,
        (*wc).name,
    );
    let _ = (*(&raw mut WAIT_CHANNELS)).remove(&WaitName((*wc).name));
    free((*wc).name as *mut ::core::ffi::c_void);
    free(wc as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_wait_for_item_client_name(
    mut item: *mut cmdq_item,
) -> *const ::core::ffi::c_char {
    let mut c: *mut client = cmdq_get_client(item);
    if c.is_null() || (*c).name.is_null() {
        return b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return (*c).name;
}
unsafe extern "C" fn cmd_wait_for_client_name(
    mut wei: *mut wait_event_item,
) -> *const ::core::ffi::c_char {
    return cmd_wait_for_item_client_name((*wei).item);
}
unsafe extern "C" fn cmd_wait_for_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut name: *const ::core::ffi::c_char = args_string(args, 0 as u_int);
    let mut wc: *mut wait_channel = ::core::ptr::null_mut::<wait_channel>();
    if args_has(args, 'E' as u_char) != 0 {
        return cmd_wait_for_event(item, name, args);
    }
    wc = (*(&raw mut WAIT_CHANNELS))
        .get(&WaitName(name))
        .copied()
        .unwrap_or(::core::ptr::null_mut::<wait_channel>());
    if args_has(args, 'l' as u_char) != 0 {
        return cmd_wait_for_list(item, wc);
    }
    if args_has(args, 'w' as u_char) != 0 {
        return cmd_wait_for_wake(item, name, args, wc);
    }
    if args_has(args, 'S' as u_char) != 0 {
        return cmd_wait_for_signal(item, name, wc);
    }
    if args_has(args, 'L' as u_char) != 0 {
        return cmd_wait_for_lock(item, name, wc);
    }
    if args_has(args, 'U' as u_char) != 0 {
        return cmd_wait_for_unlock(item, name, wc);
    }
    return cmd_wait_for_wait(item, name, wc);
}
unsafe extern "C" fn cmd_wait_for_event_print(
    mut wei: *mut wait_event_item,
    mut ep: *mut event_payload,
) {
    let mut epi: *mut event_payload_item = ::core::ptr::null_mut::<event_payload_item>();
    let mut key: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    epi = event_payload_first(ep);
    while !epi.is_null() {
        key = event_payload_item_name(epi);
        if *key as ::core::ffi::c_int != '_' as ::core::ffi::c_int {
            value = event_payload_item_print(epi);
            cmdq_print(
                (*wei).item,
                b"%s=%s\0".as_ptr() as *const ::core::ffi::c_char,
                key,
                value,
            );
            free(value as *mut ::core::ffi::c_void);
        }
        epi = event_payload_next(epi);
    }
}
unsafe extern "C" fn cmd_wait_for_event_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    mut item_data: *mut ::core::ffi::c_void,
) {
    let mut wei: *mut wait_event_item = item_data as *mut wait_event_item;
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut flag: ::core::ffi::c_int = 0;
    if (*wei).verbose != 0 {
        cmd_wait_for_event_print(wei, ep);
    }
    if !(*wei).filter.is_null() {
        ft = format_create(
            cmdq_get_client((*wei).item),
            (*wei).item,
            FORMAT_NONE,
            FORMAT_NOJOBS,
        );
        event_payload_add_formats(ep, ft, ::core::ptr::null::<::core::ffi::c_char>());
        expanded = format_expand(ft, (*wei).filter);
        flag = format_true(expanded);
        free(expanded as *mut ::core::ffi::c_void);
        format_free(ft);
        if flag == 0 {
            return;
        }
    }
    if !(*wei).entry.tqe_next.is_null() {
        (*(*wei).entry.tqe_next).entry.tqe_prev = (*wei).entry.tqe_prev;
    } else {
        wait_event_items.tqh_last = (*wei).entry.tqe_prev;
    }
    *(*wei).entry.tqe_prev = (*wei).entry.tqe_next;
    cmdq_continue((*wei).item);
    cmd_wait_for_event_free(wei);
}
unsafe extern "C" fn cmd_wait_for_event_free(mut wei: *mut wait_event_item) {
    events_remove_sink((*wei).sink);
    free((*wei).name as *mut ::core::ffi::c_void);
    free((*wei).filter as *mut ::core::ffi::c_void);
    free(wei as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_wait_for_event(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut args: *mut args,
) -> cmd_retval {
    let mut wei: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    let mut filter: *const ::core::ffi::c_char = args_get(args, 'F' as u_char);
    if hooks_valid_event_name(name) == 0 {
        cmdq_error(
            item,
            b"invalid event: %s\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'l' as u_char) != 0 {
        return cmd_wait_for_event_list(item, name);
    }
    if args_has(args, 'w' as u_char) != 0 {
        return cmd_wait_for_event_wake(item, name, args);
    }
    if cmdq_get_client(item).is_null() {
        cmdq_error(item, b"not able to wait\0".as_ptr() as *const ::core::ffi::c_char);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    wei = xcalloc(1 as size_t, ::core::mem::size_of::<wait_event_item>())
        as *mut wait_event_item;
    (*wei).item = item;
    (*wei).name = xstrdup(name);
    (*wei).filter = if !filter.is_null() {
        xstrdup(filter)
    } else {
        ::core::ptr::null_mut::<::core::ffi::c_char>()
    };
    (*wei).verbose = args_has(args, 'v' as u_char);
    (*wei).sink = events_add_sink(
        name,
        Some(
            cmd_wait_for_event_cb
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_char,
                    *mut event_payload,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        wei as *mut ::core::ffi::c_void,
    );
    (*wei).entry.tqe_next = ::core::ptr::null_mut::<wait_event_item>();
    (*wei).entry.tqe_prev = wait_event_items.tqh_last;
    *wait_event_items.tqh_last = wei;
    wait_event_items.tqh_last = &raw mut (*wei).entry.tqe_next;
    return cmd_retval::CMD_RETURN_WAIT;
}
unsafe extern "C" fn cmd_wait_for_event_list(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
) -> cmd_retval {
    let mut wei: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    wei = wait_event_items.tqh_first;
    while !wei.is_null() {
        if strcmp((*wei).name, name) == 0 as ::core::ffi::c_int {
            cmdq_print(
                item,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                cmd_wait_for_client_name(wei),
            );
        }
        wei = (*wei).entry.tqe_next;
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_wait_for_event_wake(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut args: *mut args,
) -> cmd_retval {
    let mut wei: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    let mut wei1: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    let mut client_name: *const ::core::ffi::c_char = args_get(args, 'w' as u_char);
    wei = wait_event_items.tqh_first;
    while !wei.is_null()
        && {
            wei1 = (*wei).entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        }
    {
        if strcmp((*wei).name, name) == 0 as ::core::ffi::c_int {
            if strcmp(cmd_wait_for_client_name(wei), client_name)
                == 0 as ::core::ffi::c_int
            {
                if !(*wei).entry.tqe_next.is_null() {
                    (*(*wei).entry.tqe_next).entry.tqe_prev = (*wei).entry.tqe_prev;
                } else {
                    wait_event_items.tqh_last = (*wei).entry.tqe_prev;
                }
                *(*wei).entry.tqe_prev = (*wei).entry.tqe_next;
                cmdq_continue((*wei).item);
                cmd_wait_for_event_free(wei);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }
        wei = wei1;
    }
    cmdq_error(
        item,
        b"waiter %s not found\0".as_ptr() as *const ::core::ffi::c_char,
        client_name,
    );
    return cmd_retval::CMD_RETURN_ERROR;
}
unsafe extern "C" fn cmd_wait_for_list(
    mut item: *mut cmdq_item,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    if wc.is_null() {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    wi = (*wc).waiters.tqh_first;
    while !wi.is_null() {
        cmdq_print(
            item,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            cmd_wait_for_item_client_name((*wi).item),
        );
        wi = (*wi).entry.tqe_next;
    }
    wi = (*wc).lockers.tqh_first;
    while !wi.is_null() {
        cmdq_print(
            item,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            cmd_wait_for_item_client_name((*wi).item),
        );
        wi = (*wi).entry.tqe_next;
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_wait_for_wake(
    _item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut args: *mut args,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    let mut wi1: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    let mut client_name: *const ::core::ffi::c_char = args_get(args, 'w' as u_char);
    if !wc.is_null() {
        wi = (*wc).waiters.tqh_first;
        while !wi.is_null()
            && {
                wi1 = (*wi).entry.tqe_next;
                1 as ::core::ffi::c_int != 0
            }
        {
            name = cmd_wait_for_item_client_name((*wi).item);
            if strcmp(name, client_name) != 0 as ::core::ffi::c_int {
                wi = wi1;
            } else {
                cmdq_continue((*wi).item);
                if !(*wi).entry.tqe_next.is_null() {
                    (*(*wi).entry.tqe_next).entry.tqe_prev = (*wi).entry.tqe_prev;
                } else {
                    (*wc).waiters.tqh_last = (*wi).entry.tqe_prev;
                }
                *(*wi).entry.tqe_prev = (*wi).entry.tqe_next;
                free(wi as *mut ::core::ffi::c_void);
                cmd_wait_for_remove_empty(wc);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }
        wi = (*wc).lockers.tqh_first;
        while !wi.is_null()
            && {
                wi1 = (*wi).entry.tqe_next;
                1 as ::core::ffi::c_int != 0
            }
        {
            name = cmd_wait_for_item_client_name((*wi).item);
            if strcmp(name, client_name) != 0 as ::core::ffi::c_int {
                wi = wi1;
            } else {
                cmdq_continue((*wi).item);
                if !(*wi).entry.tqe_next.is_null() {
                    (*(*wi).entry.tqe_next).entry.tqe_prev = (*wi).entry.tqe_prev;
                } else {
                    (*wc).lockers.tqh_last = (*wi).entry.tqe_prev;
                }
                *(*wi).entry.tqe_prev = (*wi).entry.tqe_next;
                free(wi as *mut ::core::ffi::c_void);
                cmd_wait_for_remove_empty(wc);
                return cmd_retval::CMD_RETURN_NORMAL;
            }
        }
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_wait_for_signal(
    _item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    let mut wi1: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    if wc.is_null() {
        wc = cmd_wait_for_add(name);
    }
    if (*wc).waiters.tqh_first.is_null() && (*wc).woken == 0 {
        log_debug(
            b"signal wait channel %s, no waiters\0".as_ptr()
                as *const ::core::ffi::c_char,
            (*wc).name,
        );
        (*wc).woken = 1 as ::core::ffi::c_int;
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    log_debug(
        b"signal wait channel %s, with waiters\0".as_ptr() as *const ::core::ffi::c_char,
        (*wc).name,
    );
    wi = (*wc).waiters.tqh_first;
    while !wi.is_null()
        && {
            wi1 = (*wi).entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        }
    {
        cmdq_continue((*wi).item);
        if !(*wi).entry.tqe_next.is_null() {
            (*(*wi).entry.tqe_next).entry.tqe_prev = (*wi).entry.tqe_prev;
        } else {
            (*wc).waiters.tqh_last = (*wi).entry.tqe_prev;
        }
        *(*wi).entry.tqe_prev = (*wi).entry.tqe_next;
        free(wi as *mut ::core::ffi::c_void);
        wi = wi1;
    }
    cmd_wait_for_remove(wc);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_wait_for_wait(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    let mut c: *mut client = cmdq_get_client(item);
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    if c.is_null() {
        cmdq_error(item, b"not able to wait\0".as_ptr() as *const ::core::ffi::c_char);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if wc.is_null() {
        wc = cmd_wait_for_add(name);
    }
    if (*wc).woken != 0 {
        log_debug(
            b"wait channel %s already woken (%p)\0".as_ptr()
                as *const ::core::ffi::c_char,
            (*wc).name,
            c,
        );
        cmd_wait_for_remove(wc);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    log_debug(
        b"wait channel %s not woken (%p)\0".as_ptr() as *const ::core::ffi::c_char,
        (*wc).name,
        c,
    );
    wi = xcalloc(1 as size_t, ::core::mem::size_of::<wait_item>()) as *mut wait_item;
    (*wi).item = item;
    (*wi).entry.tqe_next = ::core::ptr::null_mut::<wait_item>();
    (*wi).entry.tqe_prev = (*wc).waiters.tqh_last;
    *(*wc).waiters.tqh_last = wi;
    (*wc).waiters.tqh_last = &raw mut (*wi).entry.tqe_next;
    return cmd_retval::CMD_RETURN_WAIT;
}
unsafe extern "C" fn cmd_wait_for_lock(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    if cmdq_get_client(item).is_null() {
        cmdq_error(item, b"not able to lock\0".as_ptr() as *const ::core::ffi::c_char);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if wc.is_null() {
        wc = cmd_wait_for_add(name);
    }
    if (*wc).locked != 0 {
        wi = xcalloc(1 as size_t, ::core::mem::size_of::<wait_item>()) as *mut wait_item;
        (*wi).item = item;
        (*wi).entry.tqe_next = ::core::ptr::null_mut::<wait_item>();
        (*wi).entry.tqe_prev = (*wc).lockers.tqh_last;
        *(*wc).lockers.tqh_last = wi;
        (*wc).lockers.tqh_last = &raw mut (*wi).entry.tqe_next;
        return cmd_retval::CMD_RETURN_WAIT;
    }
    (*wc).locked = 1 as ::core::ffi::c_int;
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_wait_for_unlock(
    mut item: *mut cmdq_item,
    mut name: *const ::core::ffi::c_char,
    mut wc: *mut wait_channel,
) -> cmd_retval {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    if wc.is_null() || (*wc).locked == 0 {
        cmdq_error(
            item,
            b"channel %s not locked\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
        return cmd_retval::CMD_RETURN_ERROR;
    }
    wi = (*wc).lockers.tqh_first;
    if !wi.is_null() {
        cmdq_continue((*wi).item);
        if !(*wi).entry.tqe_next.is_null() {
            (*(*wi).entry.tqe_next).entry.tqe_prev = (*wi).entry.tqe_prev;
        } else {
            (*wc).lockers.tqh_last = (*wi).entry.tqe_prev;
        }
        *(*wi).entry.tqe_prev = (*wi).entry.tqe_next;
        free(wi as *mut ::core::ffi::c_void);
    } else {
        (*wc).locked = 0 as ::core::ffi::c_int;
        cmd_wait_for_remove(wc);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_wait_for_flush() {
    let mut wi: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    let mut wi1: *mut wait_item = ::core::ptr::null_mut::<wait_item>();
    let mut wei: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    let mut wei1: *mut wait_event_item = ::core::ptr::null_mut::<wait_event_item>();
    wei = wait_event_items.tqh_first;
    while !wei.is_null()
        && {
            wei1 = (*wei).entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        }
    {
        if !(*wei).entry.tqe_next.is_null() {
            (*(*wei).entry.tqe_next).entry.tqe_prev = (*wei).entry.tqe_prev;
        } else {
            wait_event_items.tqh_last = (*wei).entry.tqe_prev;
        }
        *(*wei).entry.tqe_prev = (*wei).entry.tqe_next;
        cmdq_continue((*wei).item);
        cmd_wait_for_event_free(wei);
        wei = wei1;
    }
    let channels: Vec<*mut wait_channel> = (*(&raw mut WAIT_CHANNELS))
        .values()
        .copied()
        .collect();
    for wc in channels {
        wi = (*wc).waiters.tqh_first;
        while !wi.is_null()
            && {
                wi1 = (*wi).entry.tqe_next;
                1 as ::core::ffi::c_int != 0
            }
        {
            cmdq_continue((*wi).item);
            if !(*wi).entry.tqe_next.is_null() {
                (*(*wi).entry.tqe_next).entry.tqe_prev = (*wi).entry.tqe_prev;
            } else {
                (*wc).waiters.tqh_last = (*wi).entry.tqe_prev;
            }
            *(*wi).entry.tqe_prev = (*wi).entry.tqe_next;
            free(wi as *mut ::core::ffi::c_void);
            wi = wi1;
        }
        (*wc).woken = 1 as ::core::ffi::c_int;
        wi = (*wc).lockers.tqh_first;
        while !wi.is_null()
            && {
                wi1 = (*wi).entry.tqe_next;
                1 as ::core::ffi::c_int != 0
            }
        {
            cmdq_continue((*wi).item);
            if !(*wi).entry.tqe_next.is_null() {
                (*(*wi).entry.tqe_next).entry.tqe_prev = (*wi).entry.tqe_prev;
            } else {
                (*wc).lockers.tqh_last = (*wi).entry.tqe_prev;
            }
            *(*wi).entry.tqe_prev = (*wi).entry.tqe_next;
            free(wi as *mut ::core::ffi::c_void);
            wi = wi1;
        }
        (*wc).locked = 0 as ::core::ffi::c_int;
        cmd_wait_for_remove(wc);
    }
}
unsafe extern "C" fn c2rust_run_static_initializers() {
    wait_event_items = C2Rust_Unnamed_40 {
        tqh_first: ::core::ptr::null_mut::<wait_event_item>(),
        tqh_last: &raw mut wait_event_items.tqh_first,
    };
}
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XIB"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static INIT_ARRAY: [unsafe extern "C" fn(); 1] = [c2rust_run_static_initializers];
