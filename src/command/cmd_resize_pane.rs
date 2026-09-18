use crate::src::platform::libc_bindings::{free, strtonum};
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::tty::tty;

pub use crate::src::command::arguments::args;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::command::cmd::{cmd, cmd_retval};
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, window, window_pane};
pub use crate::src::mux::window::layout_type;
pub use crate::src::terminal::grid::grid;
pub use crate::src::mux::window::layout_cell;
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;


pub use crate::src::command::cmd::cmd_entry;
pub use crate::src::command::cmd::{cmd_entry_flag, cmd_find_type};
pub use crate::src::command::arguments::args_parse;

unsafe extern "C" {
    unsafe fn events_fire_window(_: *const ::core::ffi::c_char, _: *mut window);
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn args_percentage(
        _: *mut args,
        _: u_char,
        _: ::core::ffi::c_longlong,
        _: ::core::ffi::c_longlong,
        _: ::core::ffi::c_longlong,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmd_mouse_window(
        _: *mut mouse_event,
        _: *mut *mut session,
    ) -> *mut winlink;
    unsafe fn cmd_mouse_pane(
        _: *mut mouse_event,
        _: *mut *mut session,
        _: *mut *mut winlink,
    ) -> *mut window_pane;
    unsafe fn cmdq_get_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_get_target(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_get_event(_: *mut cmdq_item) -> *mut key_event;
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn server_redraw_window(_: *mut window);
    unsafe fn server_redraw_window_borders(_: *mut window);
    unsafe fn server_unzoom_window(_: *mut window);
    unsafe fn grid_remove_history(_: *mut grid, _: u_int);
    unsafe fn window_set_active_pane(
        _: *mut window,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn window_redraw_active_switch(_: *mut window, _: *mut window_pane);
    unsafe fn window_zoom(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_unzoom(_: *mut window, _: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn window_pane_scrollbar_reserve(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_get_pane_status(_: *mut window) -> ::core::ffi::c_int;
    unsafe fn window_pane_is_floating(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn layout_resize_layout(
        _: *mut window,
        _: *mut layout_cell,
        _: layout_type,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn layout_search_by_border(
        _: *mut layout_cell,
        _: u_int,
        _: u_int,
    ) -> *mut layout_cell;
    unsafe fn layout_set_size(
        _: *mut layout_cell,
        _: u_int,
        _: u_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn layout_fix_offsets(_: *mut window);
    unsafe fn layout_fix_panes(_: *mut window, _: *mut window_pane);
    unsafe fn layout_resize_pane(
        _: *mut window_pane,
        _: layout_type,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn layout_resize_pane_to(_: *mut window_pane, _: layout_type, _: u_int);
    unsafe fn layout_resize_floating_pane(
        _: *mut window_pane,
        _: layout_type,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn layout_resize_floating_pane_to(
        _: *mut window_pane,
        _: layout_type,
        _: u_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
}
pub use crate::src::platform::libc_bindings::{
    size_t, timeval, u_char, u_int, u_short, INT_MAX, INT_MIN,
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
pub const PANE_MINIMUM: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_MAXIMUM: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINDOW_ZOOMED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PANE_STATUS_TOP: ::core::ffi::c_int = 1;
pub const PANE_STATUS_BOTTOM: ::core::ffi::c_int = 2;
pub const PANE_SCROLLBARS_RIGHT: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_LEFT: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_resize_pane_entry: cmd_entry = cmd_entry {
    name: b"resize-pane\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"resizep\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"D::L::MR::Tt:U::x:y:Z\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-MTZ] [-D lines] [-L columns] [-R columns] [-U lines] [-x width] [-y height] [-t target-pane]\0"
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
        cmd_resize_pane_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_resize_pane_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut wp: *mut window_pane = (*target).wp;
    let mut wl: *mut winlink = (*target).wl;
    let mut w: *mut window = (*wl).window;
    let mut lc: *mut layout_cell = (*wp).layout_cell;
    let mut r#type: layout_type = layout_type::LAYOUT_LEFTRIGHT;
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut argval: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let flags: [::core::ffi::c_char; 4] = [
        'U' as ::core::ffi::c_char,
        'D' as ::core::ffi::c_char,
        'L' as ::core::ffi::c_char,
        'R' as ::core::ffi::c_char,
    ];
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut flag: ::core::ffi::c_char = 0;
    let mut adjust: ::core::ffi::c_int = 0;
    let mut x: ::core::ffi::c_int = 0;
    let mut y: ::core::ffi::c_int = 0;
    let mut status: ::core::ffi::c_int = 0;
    let mut opposite: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut i: ::core::ffi::c_ulong = 0;
    let mut gd: *mut grid = (*wp).base.grid;
    if args_has(args, 'T' as u_char) != 0 {
        if !(*wp).modes.tqh_first.is_null() {
            return cmd_retval::CMD_RETURN_NORMAL;
        }
        adjust = (*(*wp).base.grid)
            .sy
            .wrapping_sub(1 as u_int)
            .wrapping_sub((*wp).base.cy) as ::core::ffi::c_int;
        if adjust > (*gd).hsize as ::core::ffi::c_int {
            adjust = (*gd).hsize as ::core::ffi::c_int;
        }
        grid_remove_history(gd, adjust as u_int);
        (*wp).base.cy = (*wp).base.cy.wrapping_add(adjust as u_int);
        (*wp).flags |= PANE_REDRAW;
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'M' as u_char) != 0 {
        return cmd_resize_pane_mouse_update(self_0, item);
    }
    if args_has(args, 'Z' as u_char) != 0 {
        if (*w).flags & WINDOW_ZOOMED != 0 {
            window_unzoom(w, 1 as ::core::ffi::c_int);
        } else {
            window_zoom(wp);
        }
        server_redraw_window(w);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    server_unzoom_window(w);
    lc = (*wp).layout_cell as *mut layout_cell;
    if args_has(args, 'x' as u_char) != 0 {
        x = args_percentage(
            args,
            'x' as u_char,
            0 as ::core::ffi::c_longlong,
            PANE_MAXIMUM as ::core::ffi::c_longlong,
            (*w).sx as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as ::core::ffi::c_int;
        if !cause.is_null() {
            cmdq_error(
                item,
                b"width %s\0".as_ptr() as *const ::core::ffi::c_char,
                cause,
            );
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        if window_pane_is_floating(wp) != 0 {
            if layout_resize_floating_pane_to(
                wp,
                layout_type::LAYOUT_LEFTRIGHT,
                x as u_int,
                &raw mut cause,
            ) != 0 as ::core::ffi::c_int
            {
                cmdq_error(
                    item,
                    b"size %s\0".as_ptr() as *const ::core::ffi::c_char,
                    cause,
                );
                free(cause as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else {
            layout_resize_pane_to(wp, layout_type::LAYOUT_LEFTRIGHT, x as u_int);
        }
    }
    if args_has(args, 'y' as u_char) != 0 {
        y = args_percentage(
            args,
            'y' as u_char,
            0 as ::core::ffi::c_longlong,
            PANE_MAXIMUM as ::core::ffi::c_longlong,
            (*w).sy as ::core::ffi::c_longlong,
            &raw mut cause,
        ) as ::core::ffi::c_int;
        if !cause.is_null() {
            cmdq_error(
                item,
                b"height %s\0".as_ptr() as *const ::core::ffi::c_char,
                cause,
            );
            free(cause as *mut ::core::ffi::c_void);
            return cmd_retval::CMD_RETURN_ERROR;
        }
        status = window_get_pane_status(w);
        match status {
            PANE_STATUS_TOP => {
                if y != INT_MAX && (*wp).yoff == 1 as ::core::ffi::c_int {
                    y += 1;
                }
            }
            PANE_STATUS_BOTTOM => {
                if y != INT_MAX
                    && ((*wp).yoff as u_int).wrapping_add((*wp).sy)
                        == (*w).sy.wrapping_sub(1 as u_int)
                {
                    y += 1;
                }
            }
            _ => {}
        }
        if window_pane_is_floating(wp) != 0 {
            if layout_resize_floating_pane_to(
                wp,
                layout_type::LAYOUT_TOPBOTTOM,
                y as u_int,
                &raw mut cause,
            ) != 0 as ::core::ffi::c_int
            {
                cmdq_error(
                    item,
                    b"size %s\0".as_ptr() as *const ::core::ffi::c_char,
                    cause,
                );
                free(cause as *mut ::core::ffi::c_void);
                return cmd_retval::CMD_RETURN_ERROR;
            }
        } else {
            layout_resize_pane_to(wp, layout_type::LAYOUT_TOPBOTTOM, y as u_int);
        }
    }
    i = 0 as ::core::ffi::c_ulong;
    while (i as usize)
        < ::core::mem::size_of::<[::core::ffi::c_char; 4]>()
            .wrapping_div(::core::mem::size_of::<::core::ffi::c_char>())
    {
        flag = flags[i as usize];
        if args_has(args, flag as u_char) != 0 {
            argval = args_get(args, flag as u_char);
            if argval.is_null() {
                if args_count(args) == 0 as u_int {
                    argval = b"1\0".as_ptr() as *const ::core::ffi::c_char;
                } else {
                    argval = args_string(args, 0 as u_int);
                }
            }
            adjust = strtonum(
                argval,
                INT_MIN as ::core::ffi::c_longlong,
                INT_MAX as ::core::ffi::c_longlong,
                &raw mut errstr,
            ) as ::core::ffi::c_int;
            if !errstr.is_null() {
                cmdq_error(
                    item,
                    b"adjustment %s\0".as_ptr() as *const ::core::ffi::c_char,
                    errstr,
                );
                return cmd_retval::CMD_RETURN_ERROR;
            }
            r#type = layout_type::LAYOUT_TOPBOTTOM;
            if flag as ::core::ffi::c_int == 'L' as ::core::ffi::c_int
                || flag as ::core::ffi::c_int == 'R' as ::core::ffi::c_int
            {
                r#type = layout_type::LAYOUT_LEFTRIGHT;
            }
            if window_pane_is_floating(wp) != 0 {
                if flag as ::core::ffi::c_int == 'L' as ::core::ffi::c_int
                    || flag as ::core::ffi::c_int == 'U' as ::core::ffi::c_int
                {
                    opposite = 1 as ::core::ffi::c_int;
                }
                if layout_resize_floating_pane(
                    wp,
                    r#type,
                    adjust,
                    opposite,
                    &raw mut cause,
                ) != 0 as ::core::ffi::c_int
                {
                    cmdq_error(
                        item,
                        b"adjustment %s\0".as_ptr() as *const ::core::ffi::c_char,
                        cause,
                    );
                    free(cause as *mut ::core::ffi::c_void);
                    return cmd_retval::CMD_RETURN_ERROR;
                }
            } else {
                if flag as ::core::ffi::c_int == 'L' as ::core::ffi::c_int
                    || flag as ::core::ffi::c_int == 'U' as ::core::ffi::c_int
                {
                    adjust = -adjust;
                }
                layout_resize_pane(wp, r#type, adjust, 1 as ::core::ffi::c_int);
            }
        }
        i = i.wrapping_add(1);
    }
    if !(*lc).parent.is_null() {
        layout_fix_offsets(w);
    }
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    events_fire_window(
        b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
        w,
    );
    server_redraw_window(w);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_resize_pane_mouse_update(
    _self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut event: *mut key_event = cmdq_get_event(item);
    let mut wp: *mut window_pane = (*target).wp;
    let mut wl: *mut winlink = (*target).wl;
    let mut w: *mut window = (*wl).window;
    let mut c: *mut client = cmdq_get_client(item);
    let mut s: *mut session = (*target).s;
    if (*event).m.valid == 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    wp = cmd_mouse_pane(
        &raw mut (*event).m,
        &raw mut s,
        ::core::ptr::null_mut::<*mut winlink>(),
    );
    if wp.is_null() || c.is_null() || (*c).session != s {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if window_pane_is_floating(wp) == 0 {
        (*c).tty.mouse_drag_update = Some(
            cmd_resize_pane_mouse_resize_tiled
                as unsafe extern "C" fn(*mut client, *mut mouse_event) -> (),
        ) as Option<unsafe extern "C" fn(*mut client, *mut mouse_event) -> ()>;
        cmd_resize_pane_mouse_resize_tiled(c, &raw mut (*event).m);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    window_redraw_active_switch(w, wp);
    window_set_active_pane(w, wp, 1 as ::core::ffi::c_int);
    (*c).tty.mouse_drag_update = Some(
        cmd_resize_pane_mouse_resize_move_floating
            as unsafe extern "C" fn(*mut client, *mut mouse_event) -> (),
    ) as Option<unsafe extern "C" fn(*mut client, *mut mouse_event) -> ()>;
    cmd_resize_pane_mouse_resize_move_floating(c, &raw mut (*event).m);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_resize_pane_mouse_resize_move_floating(
    mut c: *mut client,
    mut m: *mut mouse_event,
) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut y: ::core::ffi::c_int = 0;
    let mut ly: ::core::ffi::c_int = 0;
    let mut x: ::core::ffi::c_int = 0;
    let mut lx: ::core::ffi::c_int = 0;
    let mut sx: ::core::ffi::c_int = 0;
    let mut sy: ::core::ffi::c_int = 0;
    let mut new_sx: ::core::ffi::c_int = 0;
    let mut new_sy: ::core::ffi::c_int = 0;
    let mut left: ::core::ffi::c_int = 0;
    let mut right: ::core::ffi::c_int = 0;
    let mut new_xoff: ::core::ffi::c_int = 0;
    let mut new_yoff: ::core::ffi::c_int = 0;
    let mut resizes: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    wp = cmd_mouse_pane(m, ::core::ptr::null_mut::<*mut session>(), &raw mut wl);
    if wp.is_null() {
        (*c).tty.mouse_drag_update = None;
        return;
    }
    w = (*wl).window;
    lc = (*wp).layout_cell as *mut layout_cell;
    sx = (*wp).sx as ::core::ffi::c_int;
    sy = (*wp).sy as ::core::ffi::c_int;
    left = (*wp).xoff - 1 as ::core::ffi::c_int;
    right = (*wp).xoff + sx;
    if window_pane_scrollbar_reserve(wp) != 0 && (*w).sb_pos == PANE_SCROLLBARS_LEFT {
        left -= (*wp).scrollbar_style.width + (*wp).scrollbar_style.pad;
    } else if window_pane_scrollbar_reserve(wp) != 0
        && (*w).sb_pos == PANE_SCROLLBARS_RIGHT
    {
        right += (*wp).scrollbar_style.width + (*wp).scrollbar_style.pad;
    }
    y = (*m).y.wrapping_add((*m).oy) as ::core::ffi::c_int;
    x = (*m).x.wrapping_add((*m).ox) as ::core::ffi::c_int;
    if (*m).statusat == 0 as ::core::ffi::c_int
        && y >= (*m).statuslines as ::core::ffi::c_int
    {
        y = (y as u_int).wrapping_sub((*m).statuslines) as ::core::ffi::c_int;
    } else if (*m).statusat > 0 as ::core::ffi::c_int && y >= (*m).statusat {
        y = (*m).statusat - 1 as ::core::ffi::c_int;
    }
    ly = (*m).ly.wrapping_add((*m).oy) as ::core::ffi::c_int;
    lx = (*m).lx.wrapping_add((*m).ox) as ::core::ffi::c_int;
    if (*m).statusat == 0 as ::core::ffi::c_int
        && ly >= (*m).statuslines as ::core::ffi::c_int
    {
        ly = (ly as u_int).wrapping_sub((*m).statuslines) as ::core::ffi::c_int;
    } else if (*m).statusat > 0 as ::core::ffi::c_int && ly >= (*m).statusat {
        ly = (*m).statusat - 1 as ::core::ffi::c_int;
    }
    if (lx == left || lx == left + 1 as ::core::ffi::c_int)
        && ly == (*wp).yoff - 1 as ::core::ffi::c_int
    {
        new_sx = (*lc).g.sx.wrapping_add((lx - x) as u_int) as ::core::ffi::c_int;
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = (*lc).g.sy.wrapping_add((ly - y) as u_int) as ::core::ffi::c_int;
        if new_sy < PANE_MINIMUM {
            new_sy = PANE_MINIMUM;
        }
        new_xoff = x + 1 as ::core::ffi::c_int;
        new_yoff = y + 1 as ::core::ffi::c_int;
        layout_set_size(lc, new_sx as u_int, new_sy as u_int, new_xoff, new_yoff);
        resizes += 1;
    } else if (lx == right + 1 as ::core::ffi::c_int || lx == right)
        && ly == (*wp).yoff - 1 as ::core::ffi::c_int
    {
        new_sx = x - (*lc).g.xoff;
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = (*lc).g.sy.wrapping_add((ly - y) as u_int) as ::core::ffi::c_int;
        if new_sy < PANE_MINIMUM {
            new_sy = PANE_MINIMUM;
        }
        new_yoff = y + 1 as ::core::ffi::c_int;
        layout_set_size(lc, new_sx as u_int, new_sy as u_int, (*lc).g.xoff, new_yoff);
        resizes += 1;
    } else if (lx == left || lx == left + 1 as ::core::ffi::c_int)
        && ly == (*wp).yoff + sy
    {
        new_sx = (*lc).g.sx.wrapping_add((lx - x) as u_int) as ::core::ffi::c_int;
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = y - (*lc).g.yoff;
        if new_sy < PANE_MINIMUM {
            return;
        }
        new_xoff = x + 1 as ::core::ffi::c_int;
        layout_set_size(lc, new_sx as u_int, new_sy as u_int, new_xoff, (*lc).g.yoff);
        resizes += 1;
    } else if (lx == right + 1 as ::core::ffi::c_int || lx == right)
        && ly == (*wp).yoff + sy
    {
        new_sx = x - (*lc).g.xoff;
        if new_sx < PANE_MINIMUM {
            new_sx = PANE_MINIMUM;
        }
        new_sy = y - (*lc).g.yoff;
        if new_sy < PANE_MINIMUM {
            new_sy = PANE_MINIMUM;
        }
        layout_set_size(
            lc,
            new_sx as u_int,
            new_sy as u_int,
            (*lc).g.xoff,
            (*lc).g.yoff,
        );
        resizes += 1;
    } else if lx == right {
        new_sx = x - (*lc).g.xoff;
        if new_sx < PANE_MINIMUM {
            return;
        }
        layout_set_size(lc, new_sx as u_int, (*lc).g.sy, (*lc).g.xoff, (*lc).g.yoff);
        resizes += 1;
    } else if lx == left {
        new_sx = (*lc).g.sx.wrapping_add((lx - x) as u_int) as ::core::ffi::c_int;
        if new_sx < PANE_MINIMUM {
            return;
        }
        new_xoff = x + 1 as ::core::ffi::c_int;
        layout_set_size(lc, new_sx as u_int, (*lc).g.sy, new_xoff, (*lc).g.yoff);
        resizes += 1;
    } else if ly == (*wp).yoff + sy {
        new_sy = y - (*lc).g.yoff;
        if new_sy < PANE_MINIMUM {
            return;
        }
        layout_set_size(lc, (*lc).g.sx, new_sy as u_int, (*lc).g.xoff, (*lc).g.yoff);
        resizes += 1;
    } else if ly == (*wp).yoff - 1 as ::core::ffi::c_int {
        new_xoff = (*lc).g.xoff + (x - lx);
        new_yoff = y + 1 as ::core::ffi::c_int;
        layout_set_size(lc, (*lc).g.sx, (*lc).g.sy, new_xoff, new_yoff);
        resizes += 1;
    }
    if resizes != 0 as ::core::ffi::c_int {
        layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
        server_redraw_window(w);
        server_redraw_window_borders(w);
    }
}
unsafe extern "C" fn cmd_resize_pane_mouse_resize_tiled(
    mut c: *mut client,
    mut m: *mut mouse_event,
) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut y: u_int = 0;
    let mut ly: u_int = 0;
    let mut x: u_int = 0;
    let mut lx: u_int = 0;
    static mut offsets: [[::core::ffi::c_int; 2]; 5] = [
        [0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int],
        [0 as ::core::ffi::c_int, 1 as ::core::ffi::c_int],
        [1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int],
        [0 as ::core::ffi::c_int, -1 as ::core::ffi::c_int],
        [-1 as ::core::ffi::c_int, 0 as ::core::ffi::c_int],
    ];
    let mut cells: [*mut layout_cell; 5] = [::core::ptr::null_mut::<layout_cell>(); 5];
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut ncells: u_int = 0 as u_int;
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut resizes: u_int = 0 as u_int;
    let mut r#type: layout_type = layout_type::LAYOUT_LEFTRIGHT;
    wl = cmd_mouse_window(m, ::core::ptr::null_mut::<*mut session>());
    if wl.is_null() {
        (*c).tty.mouse_drag_update = None;
        return;
    }
    w = (*wl).window;
    y = (*m).y.wrapping_add((*m).oy);
    x = (*m).x.wrapping_add((*m).ox);
    if (*m).statusat == 0 as ::core::ffi::c_int && y >= (*m).statuslines {
        y = y.wrapping_sub((*m).statuslines);
    } else if (*m).statusat > 0 as ::core::ffi::c_int && y >= (*m).statusat as u_int {
        y = ((*m).statusat - 1 as ::core::ffi::c_int) as u_int;
    }
    ly = (*m).ly.wrapping_add((*m).oy);
    lx = (*m).lx.wrapping_add((*m).ox);
    if (*m).statusat == 0 as ::core::ffi::c_int && ly >= (*m).statuslines {
        ly = ly.wrapping_sub((*m).statuslines);
    } else if (*m).statusat > 0 as ::core::ffi::c_int && ly >= (*m).statusat as u_int {
        ly = ((*m).statusat - 1 as ::core::ffi::c_int) as u_int;
    }
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[*mut layout_cell; 5]>()
            .wrapping_div(::core::mem::size_of::<*mut layout_cell>())
    {
        lc = layout_search_by_border(
            (*w).layout_root,
            lx.wrapping_add(offsets[i as usize][0usize] as u_int),
            ly.wrapping_add(offsets[i as usize][1usize] as u_int),
        );
        if !lc.is_null() {
            j = 0 as u_int;
            while j < ncells {
                if cells[j as usize] == lc {
                    lc = ::core::ptr::null_mut::<layout_cell>();
                    break;
                } else {
                    j = j.wrapping_add(1);
                }
            }
            if !lc.is_null() {
                cells[ncells as usize] = lc;
                ncells = ncells.wrapping_add(1);
            }
        }
        i = i.wrapping_add(1);
    }
    if ncells == 0 as u_int {
        return;
    }
    i = 0 as u_int;
    while i < ncells {
        r#type = (*(*cells[i as usize]).parent).r#type;
        if y != ly && r#type.0 == layout_type::LAYOUT_TOPBOTTOM.0 {
            layout_resize_layout(
                w,
                cells[i as usize],
                r#type,
                y.wrapping_sub(ly) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            resizes = resizes.wrapping_add(1);
        } else if x != lx && r#type.0 == layout_type::LAYOUT_LEFTRIGHT.0 {
            layout_resize_layout(
                w,
                cells[i as usize],
                r#type,
                x.wrapping_sub(lx) as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            resizes = resizes.wrapping_add(1);
        }
        i = i.wrapping_add(1);
    }
    if resizes != 0 as u_int {
        server_redraw_window(w);
    }
}
