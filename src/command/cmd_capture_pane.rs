pub use crate::src::command::arguments::args;
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::tty::tty;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::command::cmd::{cmd, cmd_retval};
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::input::input_ctx;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, window, window_pane};
pub use crate::src::terminal::grid::grid;
pub use crate::src::mux::window::window_mode_entry;
pub use crate::src::terminal::screen::screen;
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::terminal::hyperlinks::hyperlinks;
pub use crate::src::mux::session::session;


pub use crate::src::command::cmd::cmd_entry;
pub use crate::src::command::cmd::{cmd_entry_flag, cmd_find_type};
pub use crate::src::command::arguments::args_parse;

unsafe extern "C" {
    #[link_name = "soma_evbuffer_get_length"]
    unsafe fn evbuffer_get_length(buf: *const evbuffer) -> size_t;
    #[link_name = "soma_evbuffer_pullup"]
    unsafe fn evbuffer_pullup(
        buf: *mut evbuffer,
        size: ssize_t,
    ) -> *mut ::core::ffi::c_uchar;
    unsafe fn xrealloc(
        _: *mut ::core::ffi::c_void,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn paste_set(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_strtonum_and_expand(
        _: *mut args,
        _: u_char,
        _: ::core::ffi::c_longlong,
        _: ::core::ffi::c_longlong,
        _: *mut cmdq_item,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn cmd_get_entry(_: *mut cmd) -> *const cmd_entry;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmdq_get_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_get_target(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn file_can_print(_: *mut client) -> ::core::ffi::c_int;
    unsafe fn file_print(_: *mut client, _: *const ::core::ffi::c_char, ...);
    unsafe fn file_print_buffer(_: *mut client, _: *mut ::core::ffi::c_void, _: size_t);
    unsafe fn server_redraw_window(_: *mut window);
    unsafe fn input_pending(_: *mut input_ctx) -> *mut evbuffer;
    unsafe fn colour_tostring(_: ::core::ffi::c_int) -> *const ::core::ffi::c_char;
    unsafe fn grid_line_flags_string(
        _: ::core::ffi::c_int,
    ) -> *const ::core::ffi::c_char;
    unsafe fn grid_cell_flags_string(
        _: ::core::ffi::c_int,
    ) -> *const ::core::ffi::c_char;
    unsafe fn grid_cell_attr_string(_: ::core::ffi::c_int) -> *const ::core::ffi::c_char;
    unsafe fn grid_line_time(_: *const grid_line) -> time_t;
    unsafe fn grid_clear_history(_: *mut grid);
    unsafe fn grid_peek_line(_: *mut grid, _: u_int) -> *const grid_line;
    unsafe fn grid_get_cell(_: *mut grid, _: u_int, _: u_int, _: *mut grid_cell);
    unsafe fn grid_get_line(_: *mut grid, _: u_int) -> *mut grid_line;
    unsafe fn grid_string_cells(
        _: *mut grid,
        _: u_int,
        _: u_int,
        _: u_int,
        _: *mut *mut grid_cell,
        _: ::core::ffi::c_int,
        _: *mut screen,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn screen_reset_hyperlinks(_: *mut screen);
    unsafe fn window_pane_reset_mode_all(_: *mut window_pane);
    unsafe fn control_write(_: *mut client, _: *const ::core::ffi::c_char, ...);
    unsafe fn utf8_stravis(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> size_t;
    unsafe fn hyperlinks_get(
        _: *mut hyperlinks,
        _: u_int,
        _: *mut *const ::core::ffi::c_char,
        _: *mut *const ::core::ffi::c_char,
        _: *mut *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
}
use crate::src::platform::libc_bindings::{free, memcpy, snprintf, strcmp, strlen};
pub use crate::src::platform::libc_bindings::{
    size_t, ssize_t, time_t,
    timeval, u_char, u_int, u_short, uint64_t, INT_MIN, SHRT_MAX,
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
pub use crate::src::platform::libc_bindings::NULL;
pub use crate::src::platform::libc_bindings::{VIS_CSTYLE, VIS_NL, VIS_OCTAL, VIS_TAB};
pub const COLOUR_FLAG_256: ::core::ffi::c_int = 0x1000000 as ::core::ffi::c_int;
pub const GRID_FLAG_FG256: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_FLAG_BG256: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const GRID_LINE_WRAPPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_LINE_EXTENDED: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const GRID_LINE_DEAD: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const GRID_LINE_START_PROMPT: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const GRID_LINE_SECOND_PROMPT: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const GRID_LINE_START_COMMAND: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const GRID_LINE_START_OUTPUT: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const GRID_LINE_END_OUTPUT: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const GRID_LINE_HYPERLINK: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const GRID_LINE_OSC133_FLAGS: ::core::ffi::c_int = GRID_LINE_START_PROMPT
    | GRID_LINE_SECOND_PROMPT | GRID_LINE_START_COMMAND | GRID_LINE_START_OUTPUT
    | GRID_LINE_END_OUTPUT;
pub const GRID_STRING_WITH_SEQUENCES: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_STRING_ESCAPE_SEQUENCES: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const GRID_STRING_TRIM_SPACES: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const GRID_STRING_EMPTY_CELLS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_capture_pane_entry: cmd_entry = cmd_entry {
    name: b"capture-pane\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"capturep\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"ab:CeE:FHIJLMNpPqRS:Tt:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-aCeFHIJLMNpPqRT] [-b buffer-name] [-E end-line] [-S start-line] [-t target-pane]\0"
        .as_ptr() as *const ::core::ffi::c_char,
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
        cmd_capture_pane_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
#[unsafe(no_mangle)]
pub static mut cmd_clear_history_entry: cmd_entry = cmd_entry {
    name: b"clear-history\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"clearhist\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"Ht:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-H] [-t target-pane]\0".as_ptr() as *const ::core::ffi::c_char,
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
        cmd_capture_pane_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_capture_pane_append(
    mut buf: *mut ::core::ffi::c_char,
    mut len: *mut size_t,
    mut line: *const ::core::ffi::c_char,
    mut linelen: size_t,
) -> *mut ::core::ffi::c_char {
    buf = xrealloc(
        buf as *mut ::core::ffi::c_void,
        (*len).wrapping_add(linelen).wrapping_add(1 as size_t),
    ) as *mut ::core::ffi::c_char;
    memcpy(
        buf.offset(*len as isize) as *mut ::core::ffi::c_void,
        line as *const ::core::ffi::c_void,
        linelen,
    );
    *len = (*len).wrapping_add(linelen);
    return buf;
}
unsafe extern "C" fn cmd_capture_pane_cell(
    mut s: *mut screen,
    mut xx: u_int,
    mut yy: u_int,
) -> *mut ::core::ffi::c_char {
    let mut gd: *mut grid = (*s).grid;
    let mut hl: *mut hyperlinks = (*s).hyperlinks;
    let mut gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut data: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut link: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut linkid: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut f: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut b: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut u: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut c: [::core::ffi::c_char; 33] = [0; 33];
    let mut uri: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut iid: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut flags: u_int = 0;
    grid_get_cell(gd, xx, yy, &raw mut gc);
    memcpy(
        &raw mut c as *mut ::core::ffi::c_char as *mut ::core::ffi::c_void,
        &raw mut gc.data.data as *mut u_char as *const ::core::ffi::c_void,
        gc.data.size as size_t,
    );
    c[gc.data.size as usize] = '\0' as ::core::ffi::c_char;
    utf8_stravis(
        &raw mut data,
        &raw mut c as *mut ::core::ffi::c_char,
        VIS_OCTAL | VIS_CSTYLE | VIS_TAB | VIS_NL,
    );
    if gc.link != 0 as u_int
        && hyperlinks_get(
            hl,
            gc.link,
            &raw mut uri,
            &raw mut iid,
            ::core::ptr::null_mut::<*const ::core::ffi::c_char>(),
        ) != 0
    {
        xasprintf(&raw mut link, b"%s\0".as_ptr() as *const ::core::ffi::c_char, uri);
        if !iid.is_null() && *iid as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            xasprintf(
                &raw mut linkid,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                iid,
            );
        } else {
            xasprintf(&raw mut linkid, b"NONE\0".as_ptr() as *const ::core::ffi::c_char);
        }
    } else {
        xasprintf(&raw mut link, b"NONE\0".as_ptr() as *const ::core::ffi::c_char);
        xasprintf(&raw mut linkid, b"NONE\0".as_ptr() as *const ::core::ffi::c_char);
    }
    flags = gc.flags as u_int;
    if gc.fg & COLOUR_FLAG_256 != 0 {
        flags |= GRID_FLAG_FG256 as u_int;
    }
    if gc.bg & COLOUR_FLAG_256 != 0 {
        flags |= GRID_FLAG_BG256 as u_int;
    }
    xasprintf(
        &raw mut f,
        b"%s[%x]\0".as_ptr() as *const ::core::ffi::c_char,
        colour_tostring(gc.fg),
        gc.fg,
    );
    xasprintf(
        &raw mut b,
        b"%s[%x]\0".as_ptr() as *const ::core::ffi::c_char,
        colour_tostring(gc.bg),
        gc.bg,
    );
    xasprintf(
        &raw mut u,
        b"%s[%x]\0".as_ptr() as *const ::core::ffi::c_char,
        colour_tostring(gc.us),
        gc.us,
    );
    xasprintf(
        &raw mut line,
        b"\t\tC %u,%u data=(%u,%u,%s) flags=%s[%x] attr=%s[%x] fg=%s bg=%s us=%s link=%s linkid=%s\n\0"
            .as_ptr() as *const ::core::ffi::c_char,
        yy,
        xx,
        gc.data.width as ::core::ffi::c_int,
        gc.data.size as ::core::ffi::c_int,
        data,
        grid_cell_flags_string(flags as ::core::ffi::c_int),
        flags,
        grid_cell_attr_string(gc.attr as ::core::ffi::c_int),
        gc.attr as ::core::ffi::c_int,
        f,
        b,
        u,
        link,
        linkid,
    );
    free(f as *mut ::core::ffi::c_void);
    free(b as *mut ::core::ffi::c_void);
    free(u as *mut ::core::ffi::c_void);
    free(link as *mut ::core::ffi::c_void);
    free(linkid as *mut ::core::ffi::c_void);
    free(data as *mut ::core::ffi::c_void);
    return line;
}
unsafe extern "C" fn cmd_capture_pane_grid(
    mut wp: *mut window_pane,
    mut len: *mut size_t,
) -> *mut ::core::ffi::c_char {
    let mut s: *mut screen = &raw mut (*wp).base;
    let mut gd: *mut grid = (*s).grid;
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut od: *mut osc133_data = ::core::ptr::null_mut::<osc133_data>();
    let mut buf: *mut ::core::ffi::c_char = xstrdup(
        b"\0".as_ptr() as *const ::core::ffi::c_char,
    );
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut p: [::core::ffi::c_char; 11] = [0; 11];
    let mut yy: u_int = 0;
    let mut xx: u_int = 0;
    let mut total: u_int = (*gd).hsize.wrapping_add((*gd).sy);
    xasprintf(
        &raw mut line,
        b"G %ux%u (%u/%u)\n\0".as_ptr() as *const ::core::ffi::c_char,
        (*gd).sx,
        (*gd).sy,
        (*gd).hsize,
        (*gd).hlimit,
    );
    buf = cmd_capture_pane_append(buf, len, line, strlen(line));
    free(line as *mut ::core::ffi::c_void);
    yy = 0 as u_int;
    while yy < total {
        gl = grid_get_line(gd, yy);
        if yy < (*gd).hsize {
            snprintf(
                &raw mut p as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 11]>(),
                b"-\0".as_ptr() as *const ::core::ffi::c_char,
            );
        } else {
            snprintf(
                &raw mut p as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 11]>(),
                b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                yy.wrapping_sub((*gd).hsize),
            );
        }
        od = &raw mut (*gl).osc133_data;
        if (*gl).flags as ::core::ffi::c_int & GRID_LINE_OSC133_FLAGS != 0 {
            xasprintf(
                &raw mut line,
                b"\tL %u (%s) flags=%s[%x] %u/%u osc133=%u,%u,%u,%u,%u\n\0".as_ptr()
                    as *const ::core::ffi::c_char,
                yy,
                &raw mut p as *mut ::core::ffi::c_char,
                grid_line_flags_string((*gl).flags as ::core::ffi::c_int),
                (*gl).flags as ::core::ffi::c_int,
                (*gl).cellused as ::core::ffi::c_int,
                (*gl).cellsize as ::core::ffi::c_int,
                (*od).prompt_col as ::core::ffi::c_int,
                (*od).cmd_col as ::core::ffi::c_int,
                (*od).out_start_col as ::core::ffi::c_int,
                (*od).out_end_col as ::core::ffi::c_int,
                (*od).exit_status as ::core::ffi::c_int,
            );
        } else {
            xasprintf(
                &raw mut line,
                b"\tL %u (%s) flags=%s[%x] %u/%u\n\0".as_ptr()
                    as *const ::core::ffi::c_char,
                yy,
                &raw mut p as *mut ::core::ffi::c_char,
                grid_line_flags_string((*gl).flags as ::core::ffi::c_int),
                (*gl).flags as ::core::ffi::c_int,
                (*gl).cellused as ::core::ffi::c_int,
                (*gl).cellsize as ::core::ffi::c_int,
            );
        }
        buf = cmd_capture_pane_append(buf, len, line, strlen(line));
        free(line as *mut ::core::ffi::c_void);
        xx = 0 as u_int;
        while xx < (*gd).sx {
            line = cmd_capture_pane_cell(s, xx, yy);
            buf = cmd_capture_pane_append(buf, len, line, strlen(line));
            free(line as *mut ::core::ffi::c_void);
            xx = xx.wrapping_add(1);
        }
        yy = yy.wrapping_add(1);
    }
    return buf;
}
unsafe extern "C" fn cmd_capture_pane_pending(
    mut args: *mut args,
    mut wp: *mut window_pane,
    mut len: *mut size_t,
) -> *mut ::core::ffi::c_char {
    let mut pending: *mut evbuffer = ::core::ptr::null_mut::<evbuffer>();
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut tmp: [::core::ffi::c_char; 5] = [0; 5];
    let mut linelen: size_t = 0;
    let mut i: u_int = 0;
    pending = input_pending((*wp).ictx);
    if pending.is_null() {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    line = evbuffer_pullup(pending, -1 as ssize_t) as *mut ::core::ffi::c_char;
    linelen = evbuffer_get_length(pending as *const evbuffer);
    buf = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    if args_has(args, 'C' as u_char) != 0 {
        i = 0 as u_int;
        while (i as size_t) < linelen {
            if *line.offset(i as isize) as ::core::ffi::c_int
                >= ' ' as ::core::ffi::c_int
                && *line.offset(i as isize) as ::core::ffi::c_int
                    != '\\' as ::core::ffi::c_int
            {
                tmp[0usize] = *line.offset(i as isize);
                tmp[1usize] = '\0' as ::core::ffi::c_char;
            } else {
                snprintf(
                    &raw mut tmp as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 5]>(),
                    b"\\%03hho\0".as_ptr() as *const ::core::ffi::c_char,
                    *line.offset(i as isize) as ::core::ffi::c_int,
                );
            }
            buf = cmd_capture_pane_append(
                buf,
                len,
                &raw mut tmp as *mut ::core::ffi::c_char,
                strlen(&raw mut tmp as *mut ::core::ffi::c_char),
            );
            i = i.wrapping_add(1);
        }
    } else {
        buf = cmd_capture_pane_append(buf, len, line, linelen);
    }
    return buf;
}
unsafe extern "C" fn cmd_capture_pane_hyperlinks(
    mut gd: *mut grid,
    mut s: *mut screen,
    mut py: u_int,
    mut links: *mut u_int,
    mut nlinks: *mut u_int,
    mut len: *mut size_t,
) -> *mut ::core::ffi::c_char {
    let mut gl: *const grid_line = grid_peek_line(gd, py);
    let mut gc: grid_cell = grid_cell {
        data: utf8_data {
            data: [0; 32],
            have: 0,
            size: 0,
            width: 0,
        },
        attr: 0,
        flags: 0,
        fg: 0,
        bg: 0,
        us: 0,
        link: 0,
    };
    let mut uri: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut line: *mut ::core::ffi::c_char = xstrdup(
        b"\0".as_ptr() as *const ::core::ffi::c_char,
    );
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    *len = 0 as size_t;
    if (*s).hyperlinks.is_null()
        || !((*gl).flags as ::core::ffi::c_int) & GRID_LINE_HYPERLINK != 0
    {
        return line;
    }
    i = 0 as u_int;
    while i < (*gl).cellused as u_int {
        grid_get_cell(gd, i, py, &raw mut gc);
        if gc.link != 0 as u_int {
            j = 0 as u_int;
            while j < *nlinks {
                if *links.offset(j as isize) == gc.link {
                    break;
                }
                j = j.wrapping_add(1);
            }
            if j == *nlinks {
                if hyperlinks_get(
                    (*s).hyperlinks,
                    gc.link,
                    &raw mut uri,
                    ::core::ptr::null_mut::<*const ::core::ffi::c_char>(),
                    ::core::ptr::null_mut::<*const ::core::ffi::c_char>(),
                ) != 0
                {
                    if *nlinks == (*gd).sx {
                        break;
                    }
                    let c2rust_fresh9 = *nlinks;
                    *nlinks = (*nlinks).wrapping_add(1);
                    *links.offset(c2rust_fresh9 as isize) = gc.link;
                    if *len != 0 as size_t {
                        line = cmd_capture_pane_append(
                            line,
                            len,
                            b" \0".as_ptr() as *const ::core::ffi::c_char,
                            1 as size_t,
                        );
                    }
                    line = cmd_capture_pane_append(line, len, uri, strlen(uri));
                }
            }
        }
        i = i.wrapping_add(1);
    }
    return line;
}
unsafe extern "C" fn cmd_capture_pane_history(
    mut args: *mut args,
    mut item: *mut cmdq_item,
    mut wp: *mut window_pane,
    mut len: *mut size_t,
) -> *mut ::core::ffi::c_char {
    let mut gd: *mut grid = ::core::ptr::null_mut::<grid>();
    let mut gl: *const grid_line = ::core::ptr::null::<grid_line>();
    let mut s: *mut screen = ::core::ptr::null_mut::<screen>();
    let mut gc: *mut grid_cell = ::core::ptr::null_mut::<grid_cell>();
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    let mut n: ::core::ffi::c_int = 0;
    let mut join_lines: ::core::ffi::c_int = 0;
    let mut number_lines: ::core::ffi::c_int = 0;
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut show_flags: ::core::ffi::c_int = 0;
    let mut show_time: ::core::ffi::c_int = 0;
    let mut hyperlinks: ::core::ffi::c_int = 0;
    let mut links: *mut u_int = ::core::ptr::null_mut::<u_int>();
    let mut nlinks: u_int = 0 as u_int;
    let mut i: u_int = 0;
    let mut sx: u_int = 0;
    let mut top: u_int = 0;
    let mut bottom: u_int = 0;
    let mut tmp: u_int = 0;
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut b: [::core::ffi::c_char; 64] = [0; 64];
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut Sflag: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut Eflag: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut linelen: size_t = 0;
    sx = (*(*wp).base.grid).sx;
    if args_has(args, 'a' as u_char) != 0 {
        gd = (*wp).base.saved_grid;
        if gd.is_null() {
            if args_has(args, 'q' as u_char) == 0 {
                cmdq_error(
                    item,
                    b"no alternate screen\0".as_ptr() as *const ::core::ffi::c_char,
                );
                return ::core::ptr::null_mut::<::core::ffi::c_char>();
            }
            return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
        }
        s = &raw mut (*wp).base;
    } else if args_has(args, 'M' as u_char) != 0 {
        wme = (*wp).modes.tqh_first;
        if !wme.is_null() && (*(*wme).mode).get_screen.is_some() {
            s = (*(*wme).mode).get_screen.expect("non-null function pointer")(wme);
            gd = (*s).grid;
        } else {
            s = &raw mut (*wp).base;
            gd = (*wp).base.grid;
        }
    } else {
        s = &raw mut (*wp).base;
        gd = (*wp).base.grid;
    }
    Sflag = args_get(args, 'S' as u_char);
    if !Sflag.is_null()
        && strcmp(Sflag, b"-\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
    {
        top = 0 as u_int;
    } else {
        n = args_strtonum_and_expand(
            args,
            'S' as u_char,
            INT_MIN as ::core::ffi::c_longlong,
            SHRT_MAX as ::core::ffi::c_longlong,
            item,
            &raw mut cause,
        ) as ::core::ffi::c_int;
        if !cause.is_null() {
            top = (*gd).hsize;
            free(cause as *mut ::core::ffi::c_void);
        } else if n < 0 as ::core::ffi::c_int && -n as u_int > (*gd).hsize {
            top = 0 as u_int;
        } else {
            top = (*gd).hsize.wrapping_add(n as u_int);
        }
        if top > (*gd).hsize.wrapping_add((*gd).sy).wrapping_sub(1 as u_int) {
            top = (*gd).hsize.wrapping_add((*gd).sy).wrapping_sub(1 as u_int);
        }
    }
    Eflag = args_get(args, 'E' as u_char);
    if !Eflag.is_null()
        && strcmp(Eflag, b"-\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
    {
        bottom = (*gd).hsize.wrapping_add((*gd).sy).wrapping_sub(1 as u_int);
    } else {
        n = args_strtonum_and_expand(
            args,
            'E' as u_char,
            INT_MIN as ::core::ffi::c_longlong,
            SHRT_MAX as ::core::ffi::c_longlong,
            item,
            &raw mut cause,
        ) as ::core::ffi::c_int;
        if !cause.is_null() {
            bottom = (*gd).hsize.wrapping_add((*gd).sy).wrapping_sub(1 as u_int);
            free(cause as *mut ::core::ffi::c_void);
        } else if n < 0 as ::core::ffi::c_int && -n as u_int > (*gd).hsize {
            bottom = 0 as u_int;
        } else {
            bottom = (*gd).hsize.wrapping_add(n as u_int);
        }
        if bottom > (*gd).hsize.wrapping_add((*gd).sy).wrapping_sub(1 as u_int) {
            bottom = (*gd).hsize.wrapping_add((*gd).sy).wrapping_sub(1 as u_int);
        }
    }
    if bottom < top {
        tmp = bottom;
        bottom = top;
        top = tmp;
    }
    join_lines = args_has(args, 'J' as u_char);
    if args_has(args, 'e' as u_char) != 0 {
        flags |= GRID_STRING_WITH_SEQUENCES;
    }
    if args_has(args, 'C' as u_char) != 0 {
        flags |= GRID_STRING_ESCAPE_SEQUENCES;
    }
    if join_lines == 0 && args_has(args, 'T' as u_char) == 0 {
        flags |= GRID_STRING_EMPTY_CELLS;
    }
    if join_lines == 0 && args_has(args, 'N' as u_char) == 0 {
        flags |= GRID_STRING_TRIM_SPACES;
    }
    number_lines = args_has(args, 'L' as u_char);
    show_flags = args_has(args, 'F' as u_char);
    show_time = args_has(args, 'I' as u_char);
    hyperlinks = args_has(args, 'H' as u_char);
    if hyperlinks != 0 {
        links = xreallocarray(NULL, (*gd).sx as size_t, ::core::mem::size_of::<u_int>())
            as *mut u_int;
    }
    i = top;
    while i <= bottom {
        if hyperlinks != 0 {
            line = cmd_capture_pane_hyperlinks(
                gd,
                s,
                i,
                links,
                &raw mut nlinks,
                &raw mut linelen,
            );
        } else {
            line = grid_string_cells(gd, 0 as u_int, i, sx, &raw mut gc, flags, s);
            linelen = strlen(line);
        }
        if hyperlinks != 0 && linelen == 0 as size_t {
            free(line as *mut ::core::ffi::c_void);
        } else {
            gl = grid_peek_line(gd, i);
            if number_lines != 0 {
                if i >= (*gd).hsize {
                    n = i.wrapping_sub((*gd).hsize) as ::core::ffi::c_int;
                } else {
                    n = i as ::core::ffi::c_int - (*gd).hsize as ::core::ffi::c_int;
                }
                n = snprintf(
                    &raw mut b as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                    b"%d \0".as_ptr() as *const ::core::ffi::c_char,
                    n,
                );
                if n >= 0 as ::core::ffi::c_int {
                    buf = cmd_capture_pane_append(
                        buf,
                        len,
                        &raw mut b as *mut ::core::ffi::c_char,
                        n as size_t,
                    );
                }
            }
            if show_time != 0 {
                n = snprintf(
                    &raw mut b as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                    b"%llu \0".as_ptr() as *const ::core::ffi::c_char,
                    grid_line_time(gl) as ::core::ffi::c_ulonglong,
                );
                if n >= 0 as ::core::ffi::c_int {
                    buf = cmd_capture_pane_append(
                        buf,
                        len,
                        &raw mut b as *mut ::core::ffi::c_char,
                        n as size_t,
                    );
                }
            }
            if show_flags != 0 {
                cp = &raw mut b as *mut ::core::ffi::c_char;
                *cp = '\0' as ::core::ffi::c_char;
                if (*gl).flags as ::core::ffi::c_int & GRID_LINE_DEAD != 0 {
                    let c2rust_fresh0 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh0 = 'D' as ::core::ffi::c_char;
                }
                if (*gl).flags as ::core::ffi::c_int & GRID_LINE_HYPERLINK != 0 {
                    let c2rust_fresh1 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh1 = 'H' as ::core::ffi::c_char;
                }
                if (*gl).flags as ::core::ffi::c_int & GRID_LINE_START_OUTPUT != 0 {
                    let c2rust_fresh2 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh2 = 'O' as ::core::ffi::c_char;
                }
                if (*gl).flags as ::core::ffi::c_int & GRID_LINE_START_PROMPT != 0 {
                    let c2rust_fresh3 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh3 = 'P' as ::core::ffi::c_char;
                }
                if (*gl).flags as ::core::ffi::c_int & GRID_LINE_WRAPPED != 0 {
                    let c2rust_fresh4 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh4 = 'W' as ::core::ffi::c_char;
                }
                if (*gl).flags as ::core::ffi::c_int & GRID_LINE_EXTENDED != 0 {
                    let c2rust_fresh5 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh5 = 'X' as ::core::ffi::c_char;
                }
                if &raw mut b as *mut ::core::ffi::c_char == cp {
                    let c2rust_fresh6 = cp;
                    cp = cp.offset(1);
                    *c2rust_fresh6 = '-' as ::core::ffi::c_char;
                }
                let c2rust_fresh7 = cp;
                cp = cp.offset(1);
                *c2rust_fresh7 = ' ' as ::core::ffi::c_char;
                *cp = '\0' as ::core::ffi::c_char;
                buf = cmd_capture_pane_append(
                    buf,
                    len,
                    &raw mut b as *mut ::core::ffi::c_char,
                    strlen(&raw mut b as *mut ::core::ffi::c_char),
                );
            }
            buf = cmd_capture_pane_append(buf, len, line, linelen);
            if join_lines == 0
                || (*gl).flags as ::core::ffi::c_int & GRID_LINE_WRAPPED == 0
            {
                let c2rust_fresh8 = *len;
                *len = (*len).wrapping_add(1);
                *buf.offset(c2rust_fresh8 as isize) = '\n' as ::core::ffi::c_char;
            }
            free(line as *mut ::core::ffi::c_void);
        }
        i = i.wrapping_add(1);
    }
    free(links as *mut ::core::ffi::c_void);
    if buf.is_null() {
        buf = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    return buf;
}
unsafe extern "C" fn cmd_capture_pane_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut c: *mut client = cmdq_get_client(item);
    let mut wp: *mut window_pane = (*cmdq_get_target(item)).wp;
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut bufname: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut len: size_t = 0;
    if cmd_get_entry(self_0) == &raw const cmd_clear_history_entry {
        window_pane_reset_mode_all(wp);
        grid_clear_history((*wp).base.grid);
        if args_has(args, 'H' as u_char) != 0 {
            screen_reset_hyperlinks((*wp).screen);
        }
        server_redraw_window((*wp).window);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    len = 0 as size_t;
    if args_has(args, 'R' as u_char) != 0 {
        buf = cmd_capture_pane_grid(wp, &raw mut len);
    } else if args_has(args, 'P' as u_char) != 0 && args_has(args, 'H' as u_char) == 0 {
        buf = cmd_capture_pane_pending(args, wp, &raw mut len);
    } else {
        buf = cmd_capture_pane_history(args, item, wp, &raw mut len);
    }
    if buf.is_null() {
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if args_has(args, 'p' as u_char) != 0 {
        if len > 0 as size_t
            && *buf.offset(len.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
                == '\n' as ::core::ffi::c_int
        {
            len = len.wrapping_sub(1);
        }
        if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
            control_write(
                c,
                b"%.*s\0".as_ptr() as *const ::core::ffi::c_char,
                len as ::core::ffi::c_int,
                buf,
            );
        } else {
            if file_can_print(c) == 0 {
                cmdq_error(
                    item,
                    b"can't write to client\0".as_ptr() as *const ::core::ffi::c_char,
                );
                free(buf as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_ERROR;
            }
            file_print_buffer(c, buf as *mut ::core::ffi::c_void, len);
            file_print(c, b"\n\0".as_ptr() as *const ::core::ffi::c_char);
        }
        free(buf as *mut ::core::ffi::c_void);
    } else {
        bufname = ::core::ptr::null::<::core::ffi::c_char>();
        if args_has(args, 'b' as u_char) != 0 {
            bufname = args_get(args, 'b' as u_char);
        }
        if paste_set(buf, len, bufname, &raw mut cause) != 0 as ::core::ffi::c_int {
            cmdq_error(item, b"%s\0".as_ptr() as *const ::core::ffi::c_char, cause);
            free(cause as *mut ::core::ffi::c_void);
            free(buf as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
