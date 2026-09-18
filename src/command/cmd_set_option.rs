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
pub use crate::src::mux::window::{winlink, window, window_pane};
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;
pub use crate::src::events::monitor::monitor_type;


pub use crate::src::config::options::options_entry;

pub use crate::src::config::options::options_array_item;

pub use crate::src::events::payload::event_payload;

pub use crate::src::command::cmd::cmd_entry;
pub use crate::src::command::cmd::{cmd_entry_flag, cmd_find_type};
pub use crate::src::command::arguments::{args_parse, args_parse_type};

unsafe extern "C" {
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    static mut global_s_options: *mut options;
    static mut global_w_options: *mut options;
    unsafe fn format_single_from_target(
        _: *mut cmdq_item,
        _: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn event_payload_create() -> *mut event_payload;
    unsafe fn event_payload_set_target(_: *mut event_payload, _: *mut cmd_find_state);
    unsafe fn event_payload_set_int(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    );
    unsafe fn event_payload_set_client(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: *mut client,
    );
    unsafe fn event_payload_set_session(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: *mut session,
    );
    unsafe fn event_payload_set_window(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: *mut window,
    );
    unsafe fn event_payload_set_pane(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: *mut window_pane,
    );
    unsafe fn events_fire(_: *const ::core::ffi::c_char, _: *mut event_payload);
    unsafe fn hooks_add_event(_: *const ::core::ffi::c_char);
    unsafe fn hooks_run(_: *mut cmdq_item, _: *const ::core::ffi::c_char);
    unsafe fn hooks_monitor_add(
        _: *mut cmdq_item,
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: monitor_type,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *mut cmd_find_state,
        _: *mut session,
    );
    unsafe fn hooks_monitor_remove(_: *mut options, _: *const ::core::ffi::c_char);
    unsafe fn options_empty(
        _: *mut options,
        _: *const options_table_entry,
    ) -> *mut options_entry;
    unsafe fn options_table_entry(_: *mut options_entry) -> *const options_table_entry;
    unsafe fn options_get_only(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *mut options_entry;
    unsafe fn options_get(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *mut options_entry;
    unsafe fn options_array_clear(_: *mut options_entry);
    unsafe fn options_array_get(
        _: *mut options_entry,
        _: *const ::core::ffi::c_char,
    ) -> *mut options_value;
    unsafe fn options_array_set(
        _: *mut options_entry,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn options_array_assign(
        _: *mut options_entry,
        _: *const ::core::ffi::c_char,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn options_is_array(_: *mut options_entry) -> ::core::ffi::c_int;
    unsafe fn options_match(
        _: *const ::core::ffi::c_char,
        _: *mut *mut ::core::ffi::c_char,
        _: *mut ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_set_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        ...
    ) -> *mut options_entry;
    unsafe fn options_scope_from_name(
        _: *mut args,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        _: *mut cmd_find_state,
        _: *mut *mut options,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn options_from_string(
        _: *mut options,
        _: *const options_table_entry,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn options_push_changes(_: *const ::core::ffi::c_char);
    unsafe fn options_remove_or_default(
        _: *mut options_entry,
        _: *const ::core::ffi::c_char,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn cmd_find_copy_state(_: *mut cmd_find_state, _: *mut cmd_find_state);
    unsafe fn cmd_get_entry(_: *mut cmd) -> *const cmd_entry;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmdq_get_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_get_target(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn monitor_parse(
        _: *const ::core::ffi::c_char,
        _: *mut *mut ::core::ffi::c_char,
        _: *mut monitor_type,
        _: *mut ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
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
#[derive(Copy, Clone)]
#[repr(C)]
pub struct options_array {
    pub rbh_root: *mut options_array_item,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union options_value {
    pub string: *mut ::core::ffi::c_char,
    pub number: ::core::ffi::c_longlong,
    pub style: style,
    pub array: options_array,
    pub cmdlist: *mut cmd_list,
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
pub const MONITOR_NOTIFY_TRUE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const OPTIONS_TABLE_WINDOW: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_set_option_entry: cmd_entry = cmd_entry {
    name: b"set-option\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"set\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"aFgopqst:uUw\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 2 as ::core::ffi::c_int,
        cb: Some(
            cmd_set_option_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-aFgopqsuUw] [-t target-pane] option [value]\0".as_ptr()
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
        cmd_set_option_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_set_window_option_entry: cmd_entry = cmd_entry {
    name: b"set-window-option\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"setw\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"aFgoqt:u\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 1 as ::core::ffi::c_int,
        upper: 2 as ::core::ffi::c_int,
        cb: Some(
            cmd_set_option_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-aFgoqu] [-t target-window] option [value]\0".as_ptr()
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
        cmd_set_option_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_set_hook_entry: cmd_entry = cmd_entry {
    name: b"set-hook\0".as_ptr() as *const ::core::ffi::c_char,
    alias: ::core::ptr::null::<::core::ffi::c_char>(),
    args: args_parse {
        template: b"agpERTt:uB:w\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 2 as ::core::ffi::c_int,
        cb: Some(
            cmd_set_option_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-agpERTuw] [-B name:what:format] [-t target-pane] [hook] [command]\0"
        .as_ptr() as *const ::core::ffi::c_char,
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
        cmd_set_option_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_set_option_args_parse(
    mut args: *mut args,
    mut idx: u_int,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    if args_has(args, 'B' as u_char) != 0 {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    if idx == 1 as u_int {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    return args_parse_type::ARGS_PARSE_STRING;
}
unsafe extern "C" fn cmd_set_hook_event_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut argument: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if args_count(args) == 0 as u_int {
        cmdq_error(item, b"missing argument\0".as_ptr() as *const ::core::ffi::c_char);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_count(args) != 1 as u_int {
        cmdq_error(item, b"too many arguments\0".as_ptr() as *const ::core::ffi::c_char);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    argument = format_single_from_target(item, args_string(args, 0 as u_int));
    if *argument as ::core::ffi::c_int != '@' as ::core::ffi::c_int {
        cmdq_error(
            item,
            b"event name must start with @\0".as_ptr() as *const ::core::ffi::c_char,
        );
        free(argument as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    ep = event_payload_create();
    event_payload_set_target(ep, target);
    c = cmdq_get_client(item);
    if !c.is_null() {
        event_payload_set_client(
            ep,
            b"client\0".as_ptr() as *const ::core::ffi::c_char,
            c,
        );
    }
    if !(*target).s.is_null() {
        event_payload_set_session(
            ep,
            b"session\0".as_ptr() as *const ::core::ffi::c_char,
            (*target).s,
        );
    }
    if !(*target).w.is_null() {
        event_payload_set_window(
            ep,
            b"window\0".as_ptr() as *const ::core::ffi::c_char,
            (*target).w,
        );
    }
    if !(*target).wl.is_null() {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*target).wl).idx,
        );
    } else if (*target).idx != -1 as ::core::ffi::c_int {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            (*target).idx,
        );
    }
    if !(*target).wp.is_null() {
        event_payload_set_pane(
            ep,
            b"pane\0".as_ptr() as *const ::core::ffi::c_char,
            (*target).wp,
        );
    }
    events_fire(argument, ep);
    free(argument as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_set_hook_monitor_exec(
    mut item: *mut cmdq_item,
    mut args: *mut args,
    mut window: ::core::ffi::c_int,
) -> cmd_retval {
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut format: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut newvalue: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut old: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut id: ::core::ffi::c_int = 0;
    let mut scope: ::core::ffi::c_int = 0;
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if args_count(args) > 1 as u_int {
        cmdq_error(item, b"too many arguments\0".as_ptr() as *const ::core::ffi::c_char);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    value = args_get(args, 'B' as u_char);
    if args_has(args, 'u' as u_char) != 0 {
        if monitor_parse(
            value,
            &raw mut name,
            &raw mut r#type,
            &raw mut id,
            &raw mut format,
        ) != 0 as ::core::ffi::c_int
        {
            name = xstrdup(value);
        }
        free(format as *mut ::core::ffi::c_void);
        format = ::core::ptr::null_mut::<::core::ffi::c_char>();
    } else if monitor_parse(
        value,
        &raw mut name,
        &raw mut r#type,
        &raw mut id,
        &raw mut format,
    ) != 0 as ::core::ffi::c_int
    {
        cmdq_error(
            item,
            b"invalid subscription: %s\0".as_ptr() as *const ::core::ffi::c_char,
            value,
        );
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if *name as ::core::ffi::c_int != '@' as ::core::ffi::c_int {
        cmdq_error(
            item,
            b"monitor hook name must start with @\0".as_ptr()
                as *const ::core::ffi::c_char,
        );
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
            cmdq_error(item, b"%s\0".as_ptr() as *const ::core::ffi::c_char, cause);
            free(cause as *mut ::core::ffi::c_void);
        } else {
            cmd_find_copy_state(&raw mut fs, target);
            if args_has(args, 'u' as u_char) != 0 {
                hooks_monitor_remove(oo, name);
            } else {
                if args_count(args) != 0 as u_int {
                    value = args_string(args, 0 as u_int);
                    if args_has(args, 'F' as u_char) != 0 {
                        expanded = format_single_from_target(item, value);
                        value = expanded;
                    }
                    o = options_get_only(oo, name);
                    if args_has(args, 'o' as u_char) == 0 || o.is_null() {
                        if args_has(args, 'a' as u_char) != 0 && !o.is_null() {
                            old = options_get_string(oo, name);
                            xasprintf(
                                &raw mut newvalue,
                                b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                                old,
                                value,
                            );
                            value = newvalue;
                        }
                        options_set_string(
                            oo,
                            name,
                            0 as ::core::ffi::c_int,
                            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                            value,
                        );
                        options_push_changes(name);
                    }
                }
                if !std::ptr::addr_eq(oo, global_options)
                    && !std::ptr::addr_eq(oo, global_s_options)
                    && !std::ptr::addr_eq(oo, global_w_options)
                {
                    s = (*target).s;
                }
                if args_has(args, 'T' as u_char) != 0 {
                    flags |= MONITOR_NOTIFY_TRUE;
                }
                hooks_monitor_add(
                    item,
                    oo,
                    name,
                    r#type,
                    id,
                    format,
                    flags,
                    &raw mut fs,
                    s,
                );
            }
            free(newvalue as *mut ::core::ffi::c_void);
            free(expanded as *mut ::core::ffi::c_void);
            free(name as *mut ::core::ffi::c_void);
            free(format as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    }
    free(newvalue as *mut ::core::ffi::c_void);
    free(expanded as *mut ::core::ffi::c_void);
    free(name as *mut ::core::ffi::c_void);
    free(format as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_ERROR;
}
unsafe extern "C" fn cmd_set_option_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut append: ::core::ffi::c_int = args_has(args, 'a' as u_char);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut r#loop: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut parent: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut po: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut argument: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut array_key: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut window: ::core::ffi::c_int = 0;
    let mut already: ::core::ffi::c_int = 0;
    let mut error: ::core::ffi::c_int = 0;
    let mut ambiguous: ::core::ffi::c_int = 0;
    let mut scope: ::core::ffi::c_int = 0;
    window = (cmd_get_entry(self_0) == &raw const cmd_set_window_option_entry)
        as ::core::ffi::c_int;
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry
        && args_has(args, 'E' as u_char) != 0
    {
        return cmd_set_hook_event_exec(self_0, item);
    }
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry
        && args_has(args, 'B' as u_char) != 0
    {
        return cmd_set_hook_monitor_exec(item, args, window);
    }
    if args_count(args) == 0 as u_int {
        cmdq_error(item, b"missing argument\0".as_ptr() as *const ::core::ffi::c_char);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    argument = format_single_from_target(item, args_string(args, 0 as u_int));
    if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry
        && args_has(args, 'R' as u_char) != 0
    {
        hooks_run(item, argument);
        free(argument as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    name = options_match(argument, &raw mut array_key, &raw mut ambiguous);
    '_fail: {
        '_out: {
            if name.is_null() {
                if args_has(args, 'q' as u_char) == 0 {
                    if ambiguous != 0 {
                        cmdq_error(
                            item,
                            b"ambiguous option: %s\0".as_ptr()
                                as *const ::core::ffi::c_char,
                            argument,
                        );
                    } else {
                        cmdq_error(
                            item,
                            b"invalid option: %s\0".as_ptr()
                                as *const ::core::ffi::c_char,
                            argument,
                        );
                    }
                    break '_fail;
                }
            } else {
                if args_count(args) < 2 as u_int {
                    value = ::core::ptr::null::<::core::ffi::c_char>();
                } else {
                    value = args_string(args, 1 as u_int);
                }
                if !value.is_null() && args_has(args, 'F' as u_char) != 0 {
                    expanded = format_single_from_target(item, value);
                    value = expanded;
                }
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
                    parent = options_get(oo, name);
                    if !array_key.is_null()
                        && (*name as ::core::ffi::c_int == '@' as ::core::ffi::c_int
                            || options_is_array(parent) == 0)
                    {
                        cmdq_error(
                            item,
                            b"not an array: %s\0".as_ptr() as *const ::core::ffi::c_char,
                            argument,
                        );
                        break '_fail;
                    } else {
                        if args_has(args, 'u' as u_char) == 0
                            && args_has(args, 'o' as u_char) != 0
                        {
                            if array_key.is_null() {
                                already = !o.is_null() as ::core::ffi::c_int;
                            } else if o.is_null() {
                                already = 0 as ::core::ffi::c_int;
                            } else if !options_array_get(o, array_key).is_null() {
                                already = 1 as ::core::ffi::c_int;
                            } else {
                                already = 0 as ::core::ffi::c_int;
                            }
                            if already != 0 {
                                if args_has(args, 'q' as u_char) != 0 {
                                    break '_out;
                                } else {
                                    cmdq_error(
                                        item,
                                        b"already set: %s\0".as_ptr() as *const ::core::ffi::c_char,
                                        argument,
                                    );
                                    break '_fail;
                                }
                            }
                        }
                        's_259: {
                            if args_has(args, 'U' as u_char) != 0
                                && scope == OPTIONS_TABLE_WINDOW
                            {
                                r#loop = (*(*target).w).panes.tqh_first;
                                loop {
                                    if r#loop.is_null() {
                                        break 's_259;
                                    }
                                    po = options_get_only((*r#loop).options, name);
                                    if !po.is_null() {
                                        if options_remove_or_default(po, array_key, &raw mut cause)
                                            != 0 as ::core::ffi::c_int
                                        {
                                            cmdq_error(
                                                item,
                                                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                                                cause,
                                            );
                                            free(cause as *mut ::core::ffi::c_void);
                                            break '_fail;
                                        }
                                    }
                                    r#loop = (*r#loop).entry.tqe_next;
                                }
                            }
                        }
                        if args_has(args, 'u' as u_char) != 0
                            || args_has(args, 'U' as u_char) != 0
                        {
                            if o.is_null() {
                                break '_out;
                            } else if options_remove_or_default(
                                o,
                                array_key,
                                &raw mut cause,
                            ) != 0 as ::core::ffi::c_int
                            {
                                cmdq_error(
                                    item,
                                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                                    cause,
                                );
                                free(cause as *mut ::core::ffi::c_void);
                                break '_fail;
                            }
                        } else if *name as ::core::ffi::c_int
                            == '@' as ::core::ffi::c_int
                        {
                            if value.is_null() {
                                cmdq_error(
                                    item,
                                    b"empty value\0".as_ptr() as *const ::core::ffi::c_char,
                                );
                                break '_fail;
                            } else {
                                options_set_string(
                                    oo,
                                    name,
                                    append,
                                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                                    value,
                                );
                                if cmd_get_entry(self_0) == &raw const cmd_set_hook_entry {
                                    hooks_add_event(name);
                                }
                            }
                        } else if array_key.is_null() && options_is_array(parent) == 0 {
                            error = options_from_string(
                                oo,
                                options_table_entry(parent),
                                (*options_table_entry(parent)).name,
                                value,
                                args_has(args, 'a' as u_char),
                                &raw mut cause,
                            );
                            if error != 0 as ::core::ffi::c_int {
                                cmdq_error(
                                    item,
                                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                                    cause,
                                );
                                free(cause as *mut ::core::ffi::c_void);
                                break '_fail;
                            }
                        } else if value.is_null() {
                            cmdq_error(
                                item,
                                b"empty value\0".as_ptr() as *const ::core::ffi::c_char,
                            );
                            break '_fail;
                        } else {
                            if o.is_null() {
                                o = options_empty(oo, options_table_entry(parent));
                            }
                            if array_key.is_null() {
                                if append == 0 {
                                    options_array_clear(o);
                                }
                                if options_array_assign(o, value, &raw mut cause)
                                    != 0 as ::core::ffi::c_int
                                {
                                    cmdq_error(
                                        item,
                                        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                                        cause,
                                    );
                                    free(cause as *mut ::core::ffi::c_void);
                                    break '_fail;
                                }
                            } else if options_array_set(
                                o,
                                array_key,
                                value,
                                append,
                                &raw mut cause,
                            ) != 0 as ::core::ffi::c_int
                            {
                                cmdq_error(
                                    item,
                                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                                    cause,
                                );
                                free(cause as *mut ::core::ffi::c_void);
                                break '_fail;
                            }
                        }
                        options_push_changes(name);
                    }
                }
            }
        }
        free(argument as *mut ::core::ffi::c_void);
        free(expanded as *mut ::core::ffi::c_void);
        free(name as *mut ::core::ffi::c_void);
        free(array_key as *mut ::core::ffi::c_void);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    free(argument as *mut ::core::ffi::c_void);
    free(expanded as *mut ::core::ffi::c_void);
    free(name as *mut ::core::ffi::c_void);
    free(array_key as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_ERROR;
}
