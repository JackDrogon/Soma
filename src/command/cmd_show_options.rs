use crate::src::platform::libc_bindings::free;
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::tty::tty;

pub use crate::src::command::arguments::args;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::config::options::options;
pub use crate::src::command::cmd::{cmd, cmd_retval};
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, window_pane};
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;
pub use crate::src::events::monitor::monitor_type;


pub use crate::src::config::options::options_entry;

pub use crate::src::config::options::options_array_item;

pub use crate::src::command::cmd::cmd_entry;
pub use crate::src::command::cmd::{cmd_entry_flag, cmd_find_type};
pub use crate::src::command::arguments::args_parse;

unsafe extern "C" {
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn format_free(_: *mut format_tree);
    unsafe fn format_add(
        _: *mut format_tree,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn format_add_tv(
        _: *mut format_tree,
        _: *const ::core::ffi::c_char,
        _: *mut timeval,
    );
    unsafe fn format_expand(
        _: *mut format_tree,
        _: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn format_single_from_target(
        _: *mut cmdq_item,
        _: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn format_create_from_target(_: *mut cmdq_item) -> *mut format_tree;
    unsafe fn hooks_is_event(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn hooks_monitor_to_string(_: *mut options_entry) -> *mut ::core::ffi::c_char;
    unsafe fn hooks_monitor_get(
        _: *mut options_entry,
        _: *mut monitor_type,
        _: *mut ::core::ffi::c_int,
        _: *mut *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn hooks_monitor_get_fire_count(_: *mut options_entry) -> u_int;
    unsafe fn hooks_monitor_get_fire_time(_: *mut options_entry) -> time_t;
    unsafe fn options_first(_: *mut options) -> *mut options_entry;
    unsafe fn options_next(_: *mut options_entry) -> *mut options_entry;
    unsafe fn options_name(_: *mut options_entry) -> *const ::core::ffi::c_char;
    unsafe fn options_get_monitor_data(
        _: *mut options_entry,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn options_get_fire_count(_: *mut options_entry) -> u_int;
    unsafe fn options_get_fire_time(_: *mut options_entry) -> time_t;
    unsafe fn options_table_entry(_: *mut options_entry) -> *const options_table_entry;
    unsafe fn options_get_only(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *mut options_entry;
    unsafe fn options_get(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *mut options_entry;
    unsafe fn options_array_first(_: *mut options_entry) -> *mut options_array_item;
    unsafe fn options_array_next(_: *mut options_array_item) -> *mut options_array_item;
    unsafe fn options_array_item_key(
        _: *mut options_array_item,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_is_array(_: *mut options_entry) -> ::core::ffi::c_int;
    unsafe fn options_is_string(_: *mut options_entry) -> ::core::ffi::c_int;
    unsafe fn options_to_string(
        _: *mut options_entry,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn options_match(
        _: *const ::core::ffi::c_char,
        _: *mut *mut ::core::ffi::c_char,
        _: *mut ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn options_scope_from_name(
        _: *mut args,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        _: *mut cmd_find_state,
        _: *mut *mut options,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn options_scope_from_flags(
        _: *mut args,
        _: ::core::ffi::c_int,
        _: *mut cmd_find_state,
        _: *mut *mut options,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    static options_table: [options_table_entry; 0];
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn cmd_get_entry(_: *mut cmd) -> *const cmd_entry;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmdq_get_target(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_print(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
}
pub use crate::src::platform::libc_bindings::{
    __time_t, size_t, time_t, timeval, u_char, u_int, u_short,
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
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct options_table_type(pub ::core::ffi::c_uint);
impl options_table_type {
    pub const OPTIONS_TABLE_STRING: Self = Self(0);
    pub const OPTIONS_TABLE_NUMBER: Self = Self(1);
    pub const OPTIONS_TABLE_KEY: Self = Self(2);
    pub const OPTIONS_TABLE_COLOUR: Self = Self(3);
    pub const OPTIONS_TABLE_FLAG: Self = Self(4);
    pub const OPTIONS_TABLE_CHOICE: Self = Self(5);
    pub const OPTIONS_TABLE_COMMAND: Self = Self(6);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct options_table_entry {
    pub name: *const ::core::ffi::c_char,
    pub alternative_name: *const ::core::ffi::c_char,
    pub r#type: options_table_type,
    pub scope: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
    pub minimum: u_int,
    pub maximum: u_int,
    pub choices: *mut *const ::core::ffi::c_char,
    pub default_str: *const ::core::ffi::c_char,
    pub default_num: ::core::ffi::c_longlong,
    pub default_arr: *mut *const ::core::ffi::c_char,
    pub separator: *const ::core::ffi::c_char,
    pub pattern: *const ::core::ffi::c_char,
    pub text: *const ::core::ffi::c_char,
    pub unit: *const ::core::ffi::c_char,
}
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_IS_HOOK: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const SHOW_OPTIONS_TEMPLATE: [::core::ffi::c_char; 202] = unsafe {
    ::core::mem::transmute::<
        [u8; 202],
        [::core::ffi::c_char; 202],
    >(
        *b"#{?option_value_only,#{option_value},#{option_name}#{?option_has_array_key,[#{option_array_key}],}#{?option_is_parent,*,}#{?option_has_value, #{?option_is_string,#{q/a:option_value},#{option_value}},}}\0",
    )
};
pub const SHOW_HOOKS_MONITOR_TEMPLATE: [::core::ffi::c_char; 61] = unsafe {
    ::core::mem::transmute::<
        [u8; 61],
        [::core::ffi::c_char; 61],
    >(*b"#{option_name}:#{hook_monitor_target}:#{hook_monitor_format}\0")
};
#[unsafe(no_mangle)]
pub static mut cmd_show_options_entry: cmd_entry = cmd_entry {
    name: b"show-options\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"show\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"AgF:Hpqst:vw\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-AgHpqsvw] [-F format] [-t target-pane] [option]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: CMD_FIND_CANFAIL,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_show_options_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_show_window_options_entry: cmd_entry = cmd_entry {
    name: b"show-window-options\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"showw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"F:gvt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-gv] [-F format] [-t target-window] [option]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_WINDOW,
        flags: CMD_FIND_CANFAIL,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_show_options_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_show_hooks_entry: cmd_entry = cmd_entry {
    name: b"show-hooks\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"BF:gpt:w\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-Bgpw] [-F format] [-t target-pane] [hook]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 0,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: CMD_FIND_CANFAIL,
    },
    flags: CMD_AFTERHOOK,
    exec: Some(
        cmd_show_options_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_show_options_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut argument: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut array_key: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut window: ::core::ffi::c_int = 0;
    let mut ambiguous: ::core::ffi::c_int = 0;
    let mut parent: ::core::ffi::c_int = 0;
    let mut print_parent: ::core::ffi::c_int = 0;
    let mut scope: ::core::ffi::c_int = 0;
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    window = (cmd_get_entry(self_0) == &raw const cmd_show_window_options_entry)
        as ::core::ffi::c_int;
    if args_count(args) == 0 as u_int {
        scope = options_scope_from_flags(
            args,
            window,
            target,
            &raw mut oo,
            &raw mut cause,
        );
        if scope == OPTIONS_TABLE_NONE {
            if args_has(args, 'q' as u_char) != 0 {
                return cmd_retval::CMD_RETURN_NORMAL;
            }
            cmdq_error(item, b"%s\0".as_ptr() as *const ::core::ffi::c_char, cause);
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry
            && args_has(args, 'B' as u_char) != 0
        {
            o = options_first(oo);
            while !o.is_null() {
                cmd_show_hooks_print_monitor(self_0, item, o);
                o = options_next(o);
            }
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        return cmd_show_options_all(self_0, item, scope, oo);
    }
    argument = format_single_from_target(item, args_string(args, 0 as u_int));
    name = options_match(argument, &raw mut array_key, &raw mut ambiguous);
    '_fail: {
        if name.is_null() {
            if args_has(args, 'q' as u_char) == 0 {
                if ambiguous != 0 {
                    cmdq_error(
                        item,
                        b"ambiguous option: %s\0".as_ptr() as *const ::core::ffi::c_char,
                        argument,
                    );
                } else {
                    cmdq_error(
                        item,
                        b"invalid option: %s\0".as_ptr() as *const ::core::ffi::c_char,
                        argument,
                    );
                }
                break '_fail;
            }
        } else {
            scope = options_scope_from_name(
                args,
                window,
                name,
                target,
                &raw mut oo,
                &raw mut cause,
            );
            if scope == OPTIONS_TABLE_NONE {
                if args_has(args, 'q' as u_char) == 0 {
                    cmdq_error(
                        item,
                        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                        cause,
                    );
                    free(cause as *mut ::core::ffi::c_void);
                    break '_fail;
                }
            } else {
                o = options_get_only(oo, name);
                if args_has(args, 'A' as u_char) != 0 && o.is_null() {
                    o = options_get(oo, name);
                    parent = 1 as ::core::ffi::c_int;
                } else {
                    parent = 0 as ::core::ffi::c_int;
                }
                if !o.is_null() {
                    if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry
                        && args_has(args, 'B' as u_char) != 0
                    {
                        cmd_show_hooks_print_monitor(self_0, item, o);
                    } else {
                        print_parent = parent;
                        if array_key.is_null() && options_is_array(o) != 0
                            && options_array_first(o).is_null()
                        {
                            print_parent = 0 as ::core::ffi::c_int;
                        }
                        cmd_show_options_print(self_0, item, o, array_key, print_parent);
                    }
                } else if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
                    if args_has(args, 'q' as u_char) == 0 {
                        cmdq_error(
                            item,
                            b"invalid option: %s\0".as_ptr()
                                as *const ::core::ffi::c_char,
                            argument,
                        );
                        break '_fail;
                    }
                }
            }
        }
        free(name as *mut ::core::ffi::c_void);
        free(array_key as *mut ::core::ffi::c_void);
        free(argument as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    free(name as *mut ::core::ffi::c_void);
    free(array_key as *mut ::core::ffi::c_void);
    free(argument as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_ERROR;
}
unsafe extern "C" fn cmd_show_options_print(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut o: *mut options_entry,
    mut array_key: *const ::core::ffi::c_char,
    mut parent: ::core::ffi::c_int,
) {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut name: *const ::core::ffi::c_char = options_name(o);
    let mut template: *const ::core::ffi::c_char = args_get(args, 'F' as u_char);
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut tv: timeval = timeval {
        tv_sec: 0 as __time_t,
        tv_usec: 0,
    };
    let mut fire_count: u_int = 0;
    let mut fire_time: time_t = 0;
    let mut is_hook: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut is_user: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut has_value: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
    let mut oe: *const options_table_entry = options_table_entry(o);
    if !array_key.is_null() {
        value = options_to_string(o, array_key, 0 as ::core::ffi::c_int);
    } else if options_is_array(o) != 0 {
        a = options_array_first(o);
        if !a.is_null() {
            while !a.is_null() {
                array_key = options_array_item_key(a);
                cmd_show_options_print(self_0, item, o, array_key, parent);
                a = options_array_next(a);
            }
            return;
        }
        if template.is_null() && args_has(args, 'v' as u_char) != 0 {
            return;
        }
        value = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        has_value = 0 as ::core::ffi::c_int;
    } else {
        value = options_to_string(
            o,
            ::core::ptr::null::<::core::ffi::c_char>(),
            0 as ::core::ffi::c_int,
        );
    }
    if template.is_null() {
        template = SHOW_OPTIONS_TEMPLATE.as_ptr();
    }
    if !oe.is_null() && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0 {
        is_hook = 1 as ::core::ffi::c_int;
    } else if oe.is_null() {
        is_user = 1 as ::core::ffi::c_int;
    }
    ft = format_create_from_target(item);
    format_add(
        ft,
        b"option_name\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        name,
    );
    format_add(
        ft,
        b"option_value\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        value,
    );
    format_add(
        ft,
        b"option_value_only\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        args_has(args, 'v' as u_char),
    );
    format_add(
        ft,
        b"option_is_parent\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        parent,
    );
    format_add(
        ft,
        b"option_is_array\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        options_is_array(o),
    );
    format_add(
        ft,
        b"option_is_string\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        options_is_string(o),
    );
    format_add(
        ft,
        b"option_is_hook\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        is_hook,
    );
    format_add(
        ft,
        b"option_is_user\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        is_user,
    );
    format_add(
        ft,
        b"option_has_value\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        has_value,
    );
    if cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry {
        fire_count = options_get_fire_count(o);
        format_add(
            ft,
            b"hook_fire_count\0".as_ptr() as *const ::core::ffi::c_char,
            b"%u\0".as_ptr() as *const ::core::ffi::c_char,
            fire_count,
        );
        fire_time = options_get_fire_time(o);
        if fire_time != 0 as time_t {
            tv.tv_sec = fire_time as __time_t;
            format_add_tv(
                ft,
                b"hook_fire_time\0".as_ptr() as *const ::core::ffi::c_char,
                &raw mut tv,
            );
        }
    }
    if !array_key.is_null() {
        format_add(
            ft,
            b"option_array_key\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            array_key,
        );
        format_add(
            ft,
            b"option_has_array_key\0".as_ptr() as *const ::core::ffi::c_char,
            b"1\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        format_add(
            ft,
            b"option_array_key\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            b"\0".as_ptr() as *const ::core::ffi::c_char,
        );
        format_add(
            ft,
            b"option_has_array_key\0".as_ptr() as *const ::core::ffi::c_char,
            b"0\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    line = format_expand(ft, template);
    format_free(ft);
    cmdq_print(item, b"%s\0".as_ptr() as *const ::core::ffi::c_char, line);
    free(line as *mut ::core::ffi::c_void);
    free(value as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_show_hooks_print_monitor(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut o: *mut options_entry,
) {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut template: *const ::core::ffi::c_char = args_get(args, 'F' as u_char);
    let mut format: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut target: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut tv: timeval = timeval {
        tv_sec: 0 as __time_t,
        tv_usec: 0,
    };
    let mut fire_count: u_int = 0;
    let mut fire_time: time_t = 0;
    let mut id: ::core::ffi::c_int = 0;
    value = hooks_monitor_to_string(o);
    if value.is_null() {
        return;
    }
    if hooks_monitor_get(o, &raw mut r#type, &raw mut id, &raw mut format) == 0 {
        free(value as *mut ::core::ffi::c_void);
        return;
    }
    if template.is_null() {
        template = SHOW_HOOKS_MONITOR_TEMPLATE.as_ptr();
    }
    match r#type {
        monitor_type::MONITOR_SESSION => {
            target = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        monitor_type::MONITOR_PANE => {
            xasprintf(
                &raw mut target,
                b"%%%d\0".as_ptr() as *const ::core::ffi::c_char,
                id,
            );
        }
        monitor_type::MONITOR_ALL_PANES => {
            target = xstrdup(b"%*\0".as_ptr() as *const ::core::ffi::c_char);
        }
        monitor_type::MONITOR_WINDOW => {
            xasprintf(
                &raw mut target,
                b"@%d\0".as_ptr() as *const ::core::ffi::c_char,
                id,
            );
        }
        monitor_type::MONITOR_ALL_WINDOWS => {
            target = xstrdup(b"@*\0".as_ptr() as *const ::core::ffi::c_char);
        }
        _ => {}
    }
    ft = format_create_from_target(item);
    format_add(
        ft,
        b"option_name\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        options_name(o),
    );
    format_add(
        ft,
        b"option_value\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        value,
    );
    format_add(
        ft,
        b"option_value_only\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_is_parent\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_is_array\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_is_string\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_is_hook\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_is_user\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_has_value\0".as_ptr() as *const ::core::ffi::c_char,
        b"%d\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    format_add(
        ft,
        b"option_array_key\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"\0".as_ptr() as *const ::core::ffi::c_char,
    );
    format_add(
        ft,
        b"option_has_array_key\0".as_ptr() as *const ::core::ffi::c_char,
        b"0\0".as_ptr() as *const ::core::ffi::c_char,
    );
    format_add(
        ft,
        b"hook_monitor_target\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        target,
    );
    format_add(
        ft,
        b"hook_monitor_format\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        format,
    );
    fire_count = hooks_monitor_get_fire_count(o);
    format_add(
        ft,
        b"hook_fire_count\0".as_ptr() as *const ::core::ffi::c_char,
        b"%u\0".as_ptr() as *const ::core::ffi::c_char,
        fire_count,
    );
    fire_time = hooks_monitor_get_fire_time(o);
    if fire_time != 0 as time_t {
        tv.tv_sec = fire_time as __time_t;
        format_add_tv(
            ft,
            b"hook_fire_time\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut tv,
        );
    }
    line = format_expand(ft, template);
    format_free(ft);
    cmdq_print(item, b"%s\0".as_ptr() as *const ::core::ffi::c_char, line);
    free(line as *mut ::core::ffi::c_void);
    free(target as *mut ::core::ffi::c_void);
    free(value as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_show_options_all(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
    mut scope: ::core::ffi::c_int,
    mut oo: *mut options,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut oe: *const options_table_entry = ::core::ptr::null::<options_table_entry>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut parent: ::core::ffi::c_int = 0;
    let mut is_user_hook: ::core::ffi::c_int = 0;
    o = options_first(oo);
    while !o.is_null() {
        if options_table_entry(o).is_null() {
            name = options_name(o);
            is_user_hook = 0 as ::core::ffi::c_int;
            if *name as ::core::ffi::c_int == '@' as ::core::ffi::c_int {
                if hooks_is_event(name) != 0 || !options_get_monitor_data(o).is_null() {
                    is_user_hook = 1 as ::core::ffi::c_int;
                }
            }
            if cmd_get_entry(self_0) != &raw const cmd_show_hooks_entry {
                if is_user_hook == 0 || args_has(args, 'H' as u_char) != 0 {
                    cmd_show_options_print(
                        self_0,
                        item,
                        o,
                        ::core::ptr::null::<::core::ffi::c_char>(),
                        0 as ::core::ffi::c_int,
                    );
                }
            } else if is_user_hook != 0 {
                cmd_show_options_print(
                    self_0,
                    item,
                    o,
                    ::core::ptr::null::<::core::ffi::c_char>(),
                    0 as ::core::ffi::c_int,
                );
            }
        }
        o = options_next(o);
    }
    oe = &raw const options_table as *const options_table_entry;
    while !(*oe).name.is_null() {
        's_96: {
            if !(*oe).scope & scope == 0 {
                if !(cmd_get_entry(self_0) != &raw const cmd_show_hooks_entry
                    && args_has(args, 'H' as u_char) == 0
                    && (*oe).flags & OPTIONS_TABLE_IS_HOOK != 0
                    || cmd_get_entry(self_0) == &raw const cmd_show_hooks_entry
                        && !(*oe).flags & OPTIONS_TABLE_IS_HOOK != 0)
                {
                    o = options_get_only(oo, (*oe).name);
                    if o.is_null() {
                        if args_has(args, 'A' as u_char) == 0 {
                            break 's_96;
                        } else {
                            o = options_get(oo, (*oe).name);
                            if o.is_null() {
                                break 's_96;
                            } else {
                                parent = 1 as ::core::ffi::c_int;
                            }
                        }
                    } else {
                        parent = 0 as ::core::ffi::c_int;
                    }
                    cmd_show_options_print(
                        self_0,
                        item,
                        o,
                        ::core::ptr::null::<::core::ffi::c_char>(),
                        parent,
                    );
                }
            }
        }
        oe = oe.offset(1);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
