use crate::src::platform::libc_bindings::{free, sscanf, strchr, strcmp, strlen, strtonum};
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
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;
pub use crate::src::events::monitor::monitor_type;


pub use crate::src::command::cmd::cmd_entry;
pub use crate::src::command::cmd::{cmd_entry_flag, cmd_find_type};
pub use crate::src::command::arguments::args_parse;

unsafe extern "C" {
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn tty_update_client_offset(_: *mut client);
    unsafe fn tty_clipboard_query(_: *mut tty);
    unsafe fn tty_set_size(_: *mut tty, _: u_int, _: u_int, _: u_int, _: u_int);
    unsafe fn tty_keys_colours(
        _: *mut tty,
        _: *const ::core::ffi::c_char,
        _: size_t,
        _: *mut size_t,
        _: *mut ::core::ffi::c_int,
        _: *mut ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn args_first_value(_: *mut args, _: u_char) -> *mut args_value;
    unsafe fn args_next_value(_: *mut args_value) -> *mut args_value;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmdq_get_target_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn server_client_set_flags(_: *mut client, _: *const ::core::ffi::c_char);
    unsafe fn server_redraw_client(_: *mut client);
    unsafe fn server_status_client(_: *mut client);
    unsafe fn recalculate_sizes_now(_: ::core::ffi::c_int);
    unsafe fn window_pane_find_by_id(_: u_int) -> *mut window_pane;
    unsafe fn monitor_parse(
        _: *const ::core::ffi::c_char,
        _: *mut *mut ::core::ffi::c_char,
        _: *mut monitor_type,
        _: *mut ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn control_set_pane_on(_: *mut client, _: *mut window_pane);
    unsafe fn control_set_pane_off(_: *mut client, _: *mut window_pane);
    unsafe fn control_continue_pane(_: *mut client, _: *mut window_pane);
    unsafe fn control_pause_pane(_: *mut client, _: *mut window_pane);
    unsafe fn control_set_window_size(_: *mut client, _: u_int, _: u_int, _: u_int);
    unsafe fn control_clear_window_size(_: *mut client, _: u_int);
    unsafe fn control_add_sub(
        _: *mut client,
        _: *const ::core::ffi::c_char,
        _: monitor_type,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
    );
    unsafe fn control_remove_sub(_: *mut client, _: *const ::core::ffi::c_char);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::src::platform::libc_bindings::{
    size_t, timeval, u_char, u_int, u_short,
    uint64_t, INT_MAX,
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
pub struct args_type(pub ::core::ffi::c_uint);
impl args_type {
    pub const ARGS_NONE: Self = Self(0);
    pub const ARGS_STRING: Self = Self(1);
    pub const ARGS_COMMANDS: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct args_value {
    pub r#type: args_type,
    pub c2rust_unnamed: C2Rust_Unnamed_36,
    pub cached: *mut ::core::ffi::c_char,
    pub entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub tqe_next: *mut args_value,
    pub tqe_prev: *mut *mut args_value,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_36 {
    pub string: *mut ::core::ffi::c_char,
    pub cmdlist: *mut cmd_list,
}
pub use crate::src::platform::libc_bindings::NULL;
pub const PANE_MINIMUM: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const WINDOW_MINIMUM: ::core::ffi::c_int = PANE_MINIMUM;
pub const WINDOW_MAXIMUM: ::core::ffi::c_int = 10000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CMD_AFTERHOOK: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CMD_CLIENT_TFLAG: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_STATUSFORCE: ::core::ffi::c_int = 0x80000 as ::core::ffi::c_int;
pub const CLIENT_SIZECHANGED: ::core::ffi::c_int = 0x400000 as ::core::ffi::c_int;
pub const CLIENT_WINDOWSIZECHANGED: ::core::ffi::c_ulonglong = 0x400000000
    as ::core::ffi::c_ulonglong;
#[unsafe(no_mangle)]
pub static mut cmd_refresh_client_entry: cmd_entry = cmd_entry {
    name: b"refresh-client\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"refresh\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"A:B:cC:Df:r:F:lLRSt:U\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 1 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-cDlLRSU] [-A pane:state] [-B name:what:format] [-C XxY] [-f flags] [-r pane:report] [-t target-client] [adjustment]\0"
        .as_ptr() as *const ::core::ffi::c_char,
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
    flags: CMD_AFTERHOOK | CMD_CLIENT_TFLAG,
    exec: Some(
        cmd_refresh_client_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_refresh_client_update_subscription(
    mut tc: *mut client,
    mut value: *const ::core::ffi::c_char,
) {
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut format: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut r#type: monitor_type = monitor_type::MONITOR_SESSION;
    let mut id: ::core::ffi::c_int = 0;
    if monitor_parse(value, &raw mut name, &raw mut r#type, &raw mut id, &raw mut format)
        != 0 as ::core::ffi::c_int
    {
        control_remove_sub(tc, value);
        return;
    }
    control_add_sub(tc, name, r#type, id, format);
    free(name as *mut ::core::ffi::c_void);
    free(format as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_refresh_client_control_client_size(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut size: *const ::core::ffi::c_char = args_get(args, 'C' as u_char);
    let mut w: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if sscanf(
        size,
        b"@%u:%ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut w,
        &raw mut x,
        &raw mut y,
    ) == 3 as ::core::ffi::c_int
    {
        if x < WINDOW_MINIMUM as u_int || x > WINDOW_MAXIMUM as u_int
            || y < WINDOW_MINIMUM as u_int || y > WINDOW_MAXIMUM as u_int
        {
            cmdq_error(
                item,
                b"size too small or too big\0".as_ptr() as *const ::core::ffi::c_char,
            );
            return cmd_retval::CMD_RETURN_ERROR;
        }
        log_debug(
            b"%s: client %s window @%u: size %ux%u\0".as_ptr()
                as *const ::core::ffi::c_char,
            b"cmd_refresh_client_control_client_size\0".as_ptr()
                as *const ::core::ffi::c_char,
            (*tc).name,
            w,
            x,
            y,
        );
        control_set_window_size(tc, w, x, y);
        (*tc).flags = ((*tc).flags as ::core::ffi::c_ulonglong
            | CLIENT_WINDOWSIZECHANGED) as uint64_t;
        recalculate_sizes_now(1 as ::core::ffi::c_int);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if sscanf(size, b"@%u:\0".as_ptr() as *const ::core::ffi::c_char, &raw mut w)
        == 1 as ::core::ffi::c_int
    {
        log_debug(
            b"%s: client %s window @%u: no size\0".as_ptr()
                as *const ::core::ffi::c_char,
            b"cmd_refresh_client_control_client_size\0".as_ptr()
                as *const ::core::ffi::c_char,
            (*tc).name,
            w,
        );
        control_clear_window_size(tc, w);
        recalculate_sizes_now(1 as ::core::ffi::c_int);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if sscanf(
        size,
        b"%u,%u\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut x,
        &raw mut y,
    ) != 2 as ::core::ffi::c_int
        && sscanf(
            size,
            b"%ux%u\0".as_ptr() as *const ::core::ffi::c_char,
            &raw mut x,
            &raw mut y,
        ) != 2 as ::core::ffi::c_int
    {
        cmdq_error(item, b"bad size argument\0".as_ptr() as *const ::core::ffi::c_char);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if x < WINDOW_MINIMUM as u_int || x > WINDOW_MAXIMUM as u_int
        || y < WINDOW_MINIMUM as u_int || y > WINDOW_MAXIMUM as u_int
    {
        cmdq_error(
            item,
            b"size too small or too big\0".as_ptr() as *const ::core::ffi::c_char,
        );
        return cmd_retval::CMD_RETURN_ERROR;
    }
    tty_set_size(&raw mut (*tc).tty, x, y, 0 as u_int, 0 as u_int);
    (*tc).flags |= CLIENT_SIZECHANGED as uint64_t;
    recalculate_sizes_now(1 as ::core::ffi::c_int);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn cmd_refresh_client_update_offset(
    mut tc: *mut client,
    mut value: *const ::core::ffi::c_char,
) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut split: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut pane: u_int = 0;
    if *value as ::core::ffi::c_int != '%' as ::core::ffi::c_int {
        return;
    }
    copy = xstrdup(value);
    split = strchr(copy, ':' as ::core::ffi::c_int);
    if !split.is_null() {
        let c2rust_fresh0 = split;
        split = split.offset(1);
        *c2rust_fresh0 = '\0' as ::core::ffi::c_char;
        if sscanf(copy, b"%%%u\0".as_ptr() as *const ::core::ffi::c_char, &raw mut pane)
            == 1 as ::core::ffi::c_int
        {
            wp = window_pane_find_by_id(pane);
            if !wp.is_null() {
                if strcmp(split, b"on\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    control_set_pane_on(tc, wp);
                } else if strcmp(split, b"off\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    control_set_pane_off(tc, wp);
                } else if strcmp(
                    split,
                    b"continue\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    control_continue_pane(tc, wp);
                } else if strcmp(
                    split,
                    b"pause\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 0 as ::core::ffi::c_int
                {
                    control_pause_pane(tc, wp);
                }
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_refresh_report(
    mut tty: *mut tty,
    mut value: *const ::core::ffi::c_char,
) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut pane: u_int = 0;
    let mut fg: ::core::ffi::c_int = 0;
    let mut bg: ::core::ffi::c_int = 0;
    let mut size: size_t = 0 as size_t;
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut split: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if *value as ::core::ffi::c_int != '%' as ::core::ffi::c_int {
        return;
    }
    copy = xstrdup(value);
    split = strchr(copy, ':' as ::core::ffi::c_int);
    if !split.is_null() {
        let c2rust_fresh1 = split;
        split = split.offset(1);
        *c2rust_fresh1 = '\0' as ::core::ffi::c_char;
        if sscanf(copy, b"%%%u\0".as_ptr() as *const ::core::ffi::c_char, &raw mut pane)
            == 1 as ::core::ffi::c_int
        {
            wp = window_pane_find_by_id(pane);
            if !wp.is_null() {
                fg = (*wp).control_fg;
                bg = (*wp).control_bg;
                if tty_keys_colours(
                    tty,
                    split,
                    strlen(split),
                    &raw mut size,
                    &raw mut fg,
                    &raw mut bg,
                ) == 0 as ::core::ffi::c_int
                {
                    if bg != (*wp).control_bg {
                        (*wp).flags |= PANE_THEMECHANGED;
                    }
                    (*wp).control_fg = fg;
                    (*wp).control_bg = bg;
                }
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_refresh_client_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut tty: *mut tty = &raw mut (*tc).tty;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut adjust: u_int = 0;
    let mut av: *mut args_value = ::core::ptr::null_mut::<args_value>();
    if args_has(args, 'c' as u_char) != 0 || args_has(args, 'L' as u_char) != 0
        || args_has(args, 'R' as u_char) != 0 || args_has(args, 'U' as u_char) != 0
        || args_has(args, 'D' as u_char) != 0
    {
        if args_count(args) == 0 as u_int {
            adjust = 1 as u_int;
        } else {
            adjust = strtonum(
                args_string(args, 0 as u_int),
                1 as ::core::ffi::c_longlong,
                INT_MAX as ::core::ffi::c_longlong,
                &raw mut errstr,
            ) as u_int;
            if !errstr.is_null() {
                cmdq_error(
                    item,
                    b"adjustment %s\0".as_ptr() as *const ::core::ffi::c_char,
                    errstr,
                );
                return cmd_retval::CMD_RETURN_ERROR;
            }
        }
        if args_has(args, 'c' as u_char) != 0 {
            (*tc).pan_window = NULL;
        } else {
            w = (*(*(*tc).session).curw).window;
            if (*tc).pan_window != w as *mut ::core::ffi::c_void {
                (*tc).pan_window = w as *mut ::core::ffi::c_void;
                (*tc).pan_ox = (*tty).oox;
                (*tc).pan_oy = (*tty).ooy;
            }
            if args_has(args, 'L' as u_char) != 0 {
                if (*tc).pan_ox > adjust {
                    (*tc).pan_ox = (*tc).pan_ox.wrapping_sub(adjust);
                } else {
                    (*tc).pan_ox = 0 as u_int;
                }
            } else if args_has(args, 'R' as u_char) != 0 {
                (*tc).pan_ox = (*tc).pan_ox.wrapping_add(adjust);
                if (*tc).pan_ox > (*w).sx.wrapping_sub((*tty).osx) {
                    (*tc).pan_ox = (*w).sx.wrapping_sub((*tty).osx);
                }
            } else if args_has(args, 'U' as u_char) != 0 {
                if (*tc).pan_oy > adjust {
                    (*tc).pan_oy = (*tc).pan_oy.wrapping_sub(adjust);
                } else {
                    (*tc).pan_oy = 0 as u_int;
                }
            } else if args_has(args, 'D' as u_char) != 0 {
                (*tc).pan_oy = (*tc).pan_oy.wrapping_add(adjust);
                if (*tc).pan_oy > (*w).sy.wrapping_sub((*tty).osy) {
                    (*tc).pan_oy = (*w).sy.wrapping_sub((*tty).osy);
                }
            }
        }
        tty_update_client_offset(tc);
        server_redraw_client(tc);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'l' as u_char) != 0 {
        tty_clipboard_query(&raw mut (*tc).tty);
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    if args_has(args, 'F' as u_char) != 0 {
        server_client_set_flags(tc, args_get(args, 'F' as u_char));
    }
    if args_has(args, 'f' as u_char) != 0 {
        server_client_set_flags(tc, args_get(args, 'f' as u_char));
    }
    if args_has(args, 'r' as u_char) != 0 {
        cmd_refresh_report(tty, args_get(args, 'r' as u_char));
    }
    if args_has(args, 'A' as u_char) != 0 {
        if !(*tc).flags & CLIENT_CONTROL as uint64_t == 0 {
            av = args_first_value(args, 'A' as u_char);
            while !av.is_null() {
                cmd_refresh_client_update_offset(tc, (*av).c2rust_unnamed.string);
                av = args_next_value(av);
            }
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    } else if args_has(args, 'B' as u_char) != 0 {
        if !(*tc).flags & CLIENT_CONTROL as uint64_t == 0 {
            av = args_first_value(args, 'B' as u_char);
            while !av.is_null() {
                cmd_refresh_client_update_subscription(tc, (*av).c2rust_unnamed.string);
                av = args_next_value(av);
            }
            return cmd_retval::CMD_RETURN_NORMAL;
        }
    } else if args_has(args, 'C' as u_char) != 0 {
        if !(*tc).flags & CLIENT_CONTROL as uint64_t == 0 {
            return cmd_refresh_client_control_client_size(self_0, item);
        }
    } else {
        if args_has(args, 'S' as u_char) != 0 {
            (*tc).flags |= CLIENT_STATUSFORCE as uint64_t;
            server_status_client(tc);
        } else {
            (*tc).flags |= CLIENT_STATUSFORCE as uint64_t;
            server_redraw_client(tc);
        }
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    cmdq_error(item, b"not a control client\0".as_ptr() as *const ::core::ffi::c_char);
    return cmd_retval::CMD_RETURN_ERROR;
}
