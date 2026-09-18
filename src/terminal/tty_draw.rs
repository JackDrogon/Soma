pub use crate::src::command::arguments::args;
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::tty::tty;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, window_pane};
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::terminal::hyperlinks::hyperlinks;
pub use crate::src::mux::session::session;


unsafe extern "C" {
    unsafe fn tty_attributes(_: *mut tty, _: *const grid_cell, _: *const tty_style_ctx);
    unsafe fn tty_region_off(_: *mut tty);
    unsafe fn tty_margin_off(_: *mut tty);
    unsafe fn tty_cursor(_: *mut tty, _: u_int, _: u_int);
    unsafe fn tty_fake_bce(
        _: *const tty,
        _: *const grid_cell,
        _: u_int,
    ) -> ::core::ffi::c_int;
    unsafe fn tty_repeat_space(_: *mut tty, _: u_int);
    unsafe fn tty_putcode(_: *mut tty, _: tty_code_code);
    unsafe fn tty_putcode_i(_: *mut tty, _: tty_code_code, _: ::core::ffi::c_int);
    unsafe fn tty_putc(_: *mut tty, _: u_char);
    unsafe fn tty_putn(_: *mut tty, _: *const ::core::ffi::c_void, _: size_t, _: u_int);
    unsafe fn tty_default_attributes(_: *mut tty, _: u_int, _: *const tty_style_ctx);
    unsafe fn tty_update_mode(_: *mut tty, _: ::core::ffi::c_int, _: *mut screen);
    unsafe fn tty_check_codeset(_: *mut tty, _: *const grid_cell) -> *const grid_cell;
    unsafe fn tty_term_has(
        _: *mut crate::src::terminal::tty::tty_term,
        _: tty_code_code,
    ) -> ::core::ffi::c_int;
    static grid_default_cell: grid_cell;
    unsafe fn grid_cells_look_equal(
        _: *const grid_cell,
        _: *const grid_cell,
    ) -> ::core::ffi::c_int;
    unsafe fn grid_get_line(_: *mut grid, _: u_int) -> *mut grid_line;
    unsafe fn grid_view_get_cell(_: *mut grid, _: u_int, _: u_int, _: *mut grid_cell);
    unsafe fn screen_select_cell(
        _: *mut screen,
        _: *mut grid_cell,
        _: *const grid_cell,
    ) -> ::core::ffi::c_int;
    unsafe fn log_get_level() -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
use crate::src::platform::libc_bindings::memcpy;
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
pub struct tty_style_ctx {
    pub defaults: *const grid_cell,
    pub palette: *mut colour_palette,
    pub dim: u_int,
    pub hyperlinks: *mut hyperlinks,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct tty_code_code(pub ::core::ffi::c_uint);
impl tty_code_code {
    pub const TTYC_ACSC: Self = Self(0);
    pub const TTYC_AM: Self = Self(1);
    pub const TTYC_AX: Self = Self(2);
    pub const TTYC_BCE: Self = Self(3);
    pub const TTYC_BEL: Self = Self(4);
    pub const TTYC_BIDI: Self = Self(5);
    pub const TTYC_BLINK: Self = Self(6);
    pub const TTYC_BOLD: Self = Self(7);
    pub const TTYC_CIVIS: Self = Self(8);
    pub const TTYC_CLEAR: Self = Self(9);
    pub const TTYC_CLMG: Self = Self(10);
    pub const TTYC_CMG: Self = Self(11);
    pub const TTYC_CNORM: Self = Self(12);
    pub const TTYC_COLORS: Self = Self(13);
    pub const TTYC_CR: Self = Self(14);
    pub const TTYC_CS: Self = Self(15);
    pub const TTYC_CSR: Self = Self(16);
    pub const TTYC_CUB: Self = Self(17);
    pub const TTYC_CUB1: Self = Self(18);
    pub const TTYC_CUD: Self = Self(19);
    pub const TTYC_CUD1: Self = Self(20);
    pub const TTYC_CUF: Self = Self(21);
    pub const TTYC_CUF1: Self = Self(22);
    pub const TTYC_CUP: Self = Self(23);
    pub const TTYC_CUU: Self = Self(24);
    pub const TTYC_CUU1: Self = Self(25);
    pub const TTYC_CVVIS: Self = Self(26);
    pub const TTYC_DCH: Self = Self(27);
    pub const TTYC_DCH1: Self = Self(28);
    pub const TTYC_DIM: Self = Self(29);
    pub const TTYC_DL: Self = Self(30);
    pub const TTYC_DL1: Self = Self(31);
    pub const TTYC_DSBP: Self = Self(32);
    pub const TTYC_DSEKS: Self = Self(33);
    pub const TTYC_DSFCS: Self = Self(34);
    pub const TTYC_DSMG: Self = Self(35);
    pub const TTYC_E3: Self = Self(36);
    pub const TTYC_ECH: Self = Self(37);
    pub const TTYC_ED: Self = Self(38);
    pub const TTYC_EL: Self = Self(39);
    pub const TTYC_EL1: Self = Self(40);
    pub const TTYC_ENACS: Self = Self(41);
    pub const TTYC_ENBP: Self = Self(42);
    pub const TTYC_ENEKS: Self = Self(43);
    pub const TTYC_ENFCS: Self = Self(44);
    pub const TTYC_ENMG: Self = Self(45);
    pub const TTYC_FSL: Self = Self(46);
    pub const TTYC_HLS: Self = Self(47);
    pub const TTYC_HOME: Self = Self(48);
    pub const TTYC_HPA: Self = Self(49);
    pub const TTYC_ICH: Self = Self(50);
    pub const TTYC_ICH1: Self = Self(51);
    pub const TTYC_IL: Self = Self(52);
    pub const TTYC_IL1: Self = Self(53);
    pub const TTYC_IND: Self = Self(54);
    pub const TTYC_INDN: Self = Self(55);
    pub const TTYC_INVIS: Self = Self(56);
    pub const TTYC_KCBT: Self = Self(57);
    pub const TTYC_KCUB1: Self = Self(58);
    pub const TTYC_KCUD1: Self = Self(59);
    pub const TTYC_KCUF1: Self = Self(60);
    pub const TTYC_KCUU1: Self = Self(61);
    pub const TTYC_KDC2: Self = Self(62);
    pub const TTYC_KDC3: Self = Self(63);
    pub const TTYC_KDC4: Self = Self(64);
    pub const TTYC_KDC5: Self = Self(65);
    pub const TTYC_KDC6: Self = Self(66);
    pub const TTYC_KDC7: Self = Self(67);
    pub const TTYC_KDCH1: Self = Self(68);
    pub const TTYC_KDN2: Self = Self(69);
    pub const TTYC_KDN3: Self = Self(70);
    pub const TTYC_KDN4: Self = Self(71);
    pub const TTYC_KDN5: Self = Self(72);
    pub const TTYC_KDN6: Self = Self(73);
    pub const TTYC_KDN7: Self = Self(74);
    pub const TTYC_KEND: Self = Self(75);
    pub const TTYC_KEND2: Self = Self(76);
    pub const TTYC_KEND3: Self = Self(77);
    pub const TTYC_KEND4: Self = Self(78);
    pub const TTYC_KEND5: Self = Self(79);
    pub const TTYC_KEND6: Self = Self(80);
    pub const TTYC_KEND7: Self = Self(81);
    pub const TTYC_KF1: Self = Self(82);
    pub const TTYC_KF10: Self = Self(83);
    pub const TTYC_KF11: Self = Self(84);
    pub const TTYC_KF12: Self = Self(85);
    pub const TTYC_KF13: Self = Self(86);
    pub const TTYC_KF14: Self = Self(87);
    pub const TTYC_KF15: Self = Self(88);
    pub const TTYC_KF16: Self = Self(89);
    pub const TTYC_KF17: Self = Self(90);
    pub const TTYC_KF18: Self = Self(91);
    pub const TTYC_KF19: Self = Self(92);
    pub const TTYC_KF2: Self = Self(93);
    pub const TTYC_KF20: Self = Self(94);
    pub const TTYC_KF21: Self = Self(95);
    pub const TTYC_KF22: Self = Self(96);
    pub const TTYC_KF23: Self = Self(97);
    pub const TTYC_KF24: Self = Self(98);
    pub const TTYC_KF25: Self = Self(99);
    pub const TTYC_KF26: Self = Self(100);
    pub const TTYC_KF27: Self = Self(101);
    pub const TTYC_KF28: Self = Self(102);
    pub const TTYC_KF29: Self = Self(103);
    pub const TTYC_KF3: Self = Self(104);
    pub const TTYC_KF30: Self = Self(105);
    pub const TTYC_KF31: Self = Self(106);
    pub const TTYC_KF32: Self = Self(107);
    pub const TTYC_KF33: Self = Self(108);
    pub const TTYC_KF34: Self = Self(109);
    pub const TTYC_KF35: Self = Self(110);
    pub const TTYC_KF36: Self = Self(111);
    pub const TTYC_KF37: Self = Self(112);
    pub const TTYC_KF38: Self = Self(113);
    pub const TTYC_KF39: Self = Self(114);
    pub const TTYC_KF4: Self = Self(115);
    pub const TTYC_KF40: Self = Self(116);
    pub const TTYC_KF41: Self = Self(117);
    pub const TTYC_KF42: Self = Self(118);
    pub const TTYC_KF43: Self = Self(119);
    pub const TTYC_KF44: Self = Self(120);
    pub const TTYC_KF45: Self = Self(121);
    pub const TTYC_KF46: Self = Self(122);
    pub const TTYC_KF47: Self = Self(123);
    pub const TTYC_KF48: Self = Self(124);
    pub const TTYC_KF49: Self = Self(125);
    pub const TTYC_KF5: Self = Self(126);
    pub const TTYC_KF50: Self = Self(127);
    pub const TTYC_KF51: Self = Self(128);
    pub const TTYC_KF52: Self = Self(129);
    pub const TTYC_KF53: Self = Self(130);
    pub const TTYC_KF54: Self = Self(131);
    pub const TTYC_KF55: Self = Self(132);
    pub const TTYC_KF56: Self = Self(133);
    pub const TTYC_KF57: Self = Self(134);
    pub const TTYC_KF58: Self = Self(135);
    pub const TTYC_KF59: Self = Self(136);
    pub const TTYC_KF6: Self = Self(137);
    pub const TTYC_KF60: Self = Self(138);
    pub const TTYC_KF61: Self = Self(139);
    pub const TTYC_KF62: Self = Self(140);
    pub const TTYC_KF63: Self = Self(141);
    pub const TTYC_KF7: Self = Self(142);
    pub const TTYC_KF8: Self = Self(143);
    pub const TTYC_KF9: Self = Self(144);
    pub const TTYC_KHOM2: Self = Self(145);
    pub const TTYC_KHOM3: Self = Self(146);
    pub const TTYC_KHOM4: Self = Self(147);
    pub const TTYC_KHOM5: Self = Self(148);
    pub const TTYC_KHOM6: Self = Self(149);
    pub const TTYC_KHOM7: Self = Self(150);
    pub const TTYC_KHOME: Self = Self(151);
    pub const TTYC_KIC2: Self = Self(152);
    pub const TTYC_KIC3: Self = Self(153);
    pub const TTYC_KIC4: Self = Self(154);
    pub const TTYC_KIC5: Self = Self(155);
    pub const TTYC_KIC6: Self = Self(156);
    pub const TTYC_KIC7: Self = Self(157);
    pub const TTYC_KICH1: Self = Self(158);
    pub const TTYC_KIND: Self = Self(159);
    pub const TTYC_KLFT2: Self = Self(160);
    pub const TTYC_KLFT3: Self = Self(161);
    pub const TTYC_KLFT4: Self = Self(162);
    pub const TTYC_KLFT5: Self = Self(163);
    pub const TTYC_KLFT6: Self = Self(164);
    pub const TTYC_KLFT7: Self = Self(165);
    pub const TTYC_KMOUS: Self = Self(166);
    pub const TTYC_KNP: Self = Self(167);
    pub const TTYC_KNXT2: Self = Self(168);
    pub const TTYC_KNXT3: Self = Self(169);
    pub const TTYC_KNXT4: Self = Self(170);
    pub const TTYC_KNXT5: Self = Self(171);
    pub const TTYC_KNXT6: Self = Self(172);
    pub const TTYC_KNXT7: Self = Self(173);
    pub const TTYC_KPP: Self = Self(174);
    pub const TTYC_KPRV2: Self = Self(175);
    pub const TTYC_KPRV3: Self = Self(176);
    pub const TTYC_KPRV4: Self = Self(177);
    pub const TTYC_KPRV5: Self = Self(178);
    pub const TTYC_KPRV6: Self = Self(179);
    pub const TTYC_KPRV7: Self = Self(180);
    pub const TTYC_KRI: Self = Self(181);
    pub const TTYC_KRIT2: Self = Self(182);
    pub const TTYC_KRIT3: Self = Self(183);
    pub const TTYC_KRIT4: Self = Self(184);
    pub const TTYC_KRIT5: Self = Self(185);
    pub const TTYC_KRIT6: Self = Self(186);
    pub const TTYC_KRIT7: Self = Self(187);
    pub const TTYC_KUP2: Self = Self(188);
    pub const TTYC_KUP3: Self = Self(189);
    pub const TTYC_KUP4: Self = Self(190);
    pub const TTYC_KUP5: Self = Self(191);
    pub const TTYC_KUP6: Self = Self(192);
    pub const TTYC_KUP7: Self = Self(193);
    pub const TTYC_MS: Self = Self(194);
    pub const TTYC_NOBR: Self = Self(195);
    pub const TTYC_OL: Self = Self(196);
    pub const TTYC_OP: Self = Self(197);
    pub const TTYC_RECT: Self = Self(198);
    pub const TTYC_REV: Self = Self(199);
    pub const TTYC_RGB: Self = Self(200);
    pub const TTYC_RI: Self = Self(201);
    pub const TTYC_RIN: Self = Self(202);
    pub const TTYC_RMACS: Self = Self(203);
    pub const TTYC_RMCUP: Self = Self(204);
    pub const TTYC_RMKX: Self = Self(205);
    pub const TTYC_SE: Self = Self(206);
    pub const TTYC_SETAB: Self = Self(207);
    pub const TTYC_SETAF: Self = Self(208);
    pub const TTYC_SETAL: Self = Self(209);
    pub const TTYC_SETRGBB: Self = Self(210);
    pub const TTYC_SETRGBF: Self = Self(211);
    pub const TTYC_SETULC: Self = Self(212);
    pub const TTYC_SETULC1: Self = Self(213);
    pub const TTYC_SGR0: Self = Self(214);
    pub const TTYC_SITM: Self = Self(215);
    pub const TTYC_SMACS: Self = Self(216);
    pub const TTYC_SMCUP: Self = Self(217);
    pub const TTYC_SMKX: Self = Self(218);
    pub const TTYC_SMOL: Self = Self(219);
    pub const TTYC_SMSO: Self = Self(220);
    pub const TTYC_SMUL: Self = Self(221);
    pub const TTYC_SMULX: Self = Self(222);
    pub const TTYC_SMXX: Self = Self(223);
    pub const TTYC_SPB: Self = Self(224);
    pub const TTYC_SXL: Self = Self(225);
    pub const TTYC_SS: Self = Self(226);
    pub const TTYC_SWD: Self = Self(227);
    pub const TTYC_SYNC: Self = Self(228);
    pub const TTYC_TC: Self = Self(229);
    pub const TTYC_TSL: Self = Self(230);
    pub const TTYC_U8: Self = Self(231);
    pub const TTYC_VPA: Self = Self(232);
    pub const TTYC_XT: Self = Self(233);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct tty_draw_line_state(pub ::core::ffi::c_uint);
impl tty_draw_line_state {
    pub const TTY_DRAW_LINE_FIRST: Self = Self(0);
    pub const TTY_DRAW_LINE_FLUSH: Self = Self(1);
    pub const TTY_DRAW_LINE_NEW1: Self = Self(2);
    pub const TTY_DRAW_LINE_NEW2: Self = Self(3);
    pub const TTY_DRAW_LINE_EMPTY: Self = Self(4);
    pub const TTY_DRAW_LINE_SAME: Self = Self(5);
    pub const TTY_DRAW_LINE_DONE: Self = Self(6);
}
pub const GRID_ATTR_CHARSET: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const GRID_FLAG_PADDING: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const GRID_FLAG_SELECTED: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const GRID_FLAG_CLEARED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const GRID_FLAG_TAB: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const GRID_LINE_WRAPPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TTY_NOCURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
static mut tty_draw_line_states: [*const ::core::ffi::c_char; 7] = [
    b"FIRST\0".as_ptr() as *const ::core::ffi::c_char,
    b"FLUSH\0".as_ptr() as *const ::core::ffi::c_char,
    b"NEW1\0".as_ptr() as *const ::core::ffi::c_char,
    b"NEW2\0".as_ptr() as *const ::core::ffi::c_char,
    b"EMPTY\0".as_ptr() as *const ::core::ffi::c_char,
    b"SAME\0".as_ptr() as *const ::core::ffi::c_char,
    b"DONE\0".as_ptr() as *const ::core::ffi::c_char,
];
unsafe extern "C" fn tty_draw_line_clear(
    mut tty: *mut tty,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut defaults: *const grid_cell,
    mut bg: u_int,
    mut wrapped: ::core::ffi::c_int,
) {
    if nx == 0 as u_int {
        return;
    }
    if (*(*tty).client).overlay_check.is_none() && wrapped == 0 && nx >= 10 as u_int
        && tty_fake_bce(tty, defaults, bg) == 0
    {
        if px.wrapping_add(nx) >= (*tty).sx
            && tty_term_has((*tty).term, tty_code_code::TTYC_EL) != 0
        {
            tty_cursor(tty, px, py);
            tty_putcode(tty, tty_code_code::TTYC_EL);
            return;
        }
        if px == 0 as u_int && tty_term_has((*tty).term, tty_code_code::TTYC_EL1) != 0 {
            tty_cursor(tty, px.wrapping_add(nx).wrapping_sub(1 as u_int), py);
            tty_putcode(tty, tty_code_code::TTYC_EL1);
            return;
        }
        if tty_term_has((*tty).term, tty_code_code::TTYC_ECH) != 0 {
            tty_cursor(tty, px, py);
            tty_putcode_i(tty, tty_code_code::TTYC_ECH, nx as ::core::ffi::c_int);
            return;
        }
    }
    if px != 0 as u_int || wrapped == 0 {
        tty_cursor(tty, px, py);
    }
    if nx == 1 as u_int {
        tty_putc(tty, ' ' as u_char);
    } else if nx == 2 as u_int {
        tty_putn(
            tty,
            b"  \0".as_ptr() as *const ::core::ffi::c_char as *const ::core::ffi::c_void,
            2 as size_t,
            2 as u_int,
        );
    } else {
        tty_repeat_space(tty, nx);
    };
}
unsafe extern "C" fn tty_draw_line_get_empty(
    mut gc: *const grid_cell,
    mut last: *const grid_cell,
    mut nx: u_int,
) -> u_int {
    let mut empty: u_int = 0 as u_int;
    if (*gc).data.width as u_int > nx {
        empty = nx;
    } else if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_PADDING != 0 {
        empty = 1 as u_int;
    } else if (*gc).data.width as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
        empty = 1 as u_int;
    } else if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_SELECTED != 0 {
        empty = 0 as u_int;
    } else if (*gc).bg == (*last).bg
        && (*gc).attr as ::core::ffi::c_int == 0 as ::core::ffi::c_int
        && (*gc).link == 0 as u_int
    {
        if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_CLEARED != 0 {
            empty = 1 as u_int;
        } else if (*gc).flags as ::core::ffi::c_int & GRID_FLAG_TAB != 0 {
            empty = (*gc).data.width as u_int;
        } else if (*gc).data.size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
            && *(&raw const (*gc).data.data as *const u_char) as ::core::ffi::c_int
                == ' ' as ::core::ffi::c_int
        {
            empty = 1 as u_int;
        }
    }
    return empty;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tty_draw_line(
    mut tty: *mut tty,
    mut s: *mut screen,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut atx: u_int,
    mut aty: u_int,
    mut style_ctx: *const tty_style_ctx,
) {
    let mut gd: *mut grid = (*s).grid as *mut grid;
    let mut gcp: *const grid_cell = ::core::ptr::null::<grid_cell>();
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
    let mut ngc: grid_cell = grid_cell {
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
    let mut last: grid_cell = grid_cell {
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
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut last_i: u_int = 0;
    let mut cx: u_int = 0;
    let mut ex: u_int = 0;
    let mut width: u_int = 0;
    let mut cellsize: u_int = 0;
    let mut bg: u_int = 0;
    let mut flags: ::core::ffi::c_int = 0;
    let mut empty: ::core::ffi::c_int = 0;
    let mut wrapped: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut buf: [::core::ffi::c_char; 1000] = [0; 1000];
    let mut len: size_t = 0;
    let mut current_state: tty_draw_line_state = tty_draw_line_state::TTY_DRAW_LINE_FIRST;
    let mut next_state: tty_draw_line_state = tty_draw_line_state::TTY_DRAW_LINE_FIRST;
    let mut default_style_ctx: tty_style_ctx = tty_style_ctx {
        defaults: ::core::ptr::null::<grid_cell>(),
        palette: ::core::ptr::null_mut::<colour_palette>(),
        dim: 0,
        hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
    };
    let mut defaults: *const grid_cell = ::core::ptr::null::<grid_cell>();
    if style_ctx.is_null() {
        default_style_ctx.defaults = &raw const grid_default_cell;
        default_style_ctx.hyperlinks = (*s).hyperlinks;
        style_ctx = &raw mut default_style_ctx;
    }
    defaults = (*style_ctx).defaults;
    log_debug(
        b"%s: px=%u py=%u nx=%u atx=%u aty=%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"tty_draw_line\0".as_ptr() as *const ::core::ffi::c_char,
        px,
        py,
        nx,
        atx,
        aty,
    );
    if atx >= (*tty).sx {
        return;
    }
    if atx.wrapping_add(nx) >= (*tty).sx {
        nx = (*tty).sx.wrapping_sub(atx);
    }
    if nx == 0 as u_int {
        return;
    }
    cellsize = (*grid_get_line(gd, (*gd).hsize.wrapping_add(py))).cellsize as u_int;
    if (*(*s).grid).sx > cellsize {
        ex = cellsize;
    } else {
        ex = (*(*s).grid).sx;
    }
    log_debug(
        b"%s: drawing %u-%u,%u (end %u) at %u,%u; defaults: fg=%d, bg=%d\0".as_ptr()
            as *const ::core::ffi::c_char,
        b"tty_draw_line\0".as_ptr() as *const ::core::ffi::c_char,
        px,
        px.wrapping_add(nx),
        py,
        ex,
        atx,
        aty,
        (*defaults).fg,
        (*defaults).bg,
    );
    flags = (*tty).flags & TTY_NOCURSOR;
    (*tty).flags |= TTY_NOCURSOR;
    tty_update_mode(tty, (*tty).mode, s);
    tty_region_off(tty);
    tty_margin_off(tty);
    memcpy(
        &raw mut last as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    last.bg = (*defaults).bg;
    tty_default_attributes(tty, 8 as u_int, style_ctx);
    cx = 0 as u_int;
    i = px;
    while i < px.wrapping_add(nx) {
        grid_view_get_cell(gd, i, py, &raw mut gc);
        if !(gc.flags as ::core::ffi::c_int) & GRID_FLAG_PADDING != 0 {
            break;
        }
        cx = cx.wrapping_add(1);
        i = i.wrapping_add(1);
    }
    '_out: {
        if cx != 0 as u_int {
            i = px.wrapping_add(1 as u_int);
            while i > 0 as u_int {
                grid_view_get_cell(gd, i.wrapping_sub(1 as u_int), py, &raw mut gc);
                if !(gc.flags as ::core::ffi::c_int) & GRID_FLAG_PADDING != 0 {
                    break;
                }
                i = i.wrapping_sub(1);
            }
            if i == 0 as u_int {
                bg = (*defaults).bg as u_int;
            } else {
                bg = gc.bg as u_int;
                if gc.flags as ::core::ffi::c_int & GRID_FLAG_SELECTED != 0 {
                    memcpy(
                        &raw mut ngc as *mut ::core::ffi::c_void,
                        &raw mut gc as *const ::core::ffi::c_void,
                        ::core::mem::size_of::<grid_cell>(),
                    );
                    if screen_select_cell(s, &raw mut ngc, &raw mut gc) != 0 {
                        bg = ngc.bg as u_int;
                    }
                }
            }
            tty_attributes(tty, &raw mut last, style_ctx);
            log_debug(
                b"%s: clearing %u padding cells\0".as_ptr()
                    as *const ::core::ffi::c_char,
                b"tty_draw_line\0".as_ptr() as *const ::core::ffi::c_char,
                cx,
            );
            tty_draw_line_clear(
                tty,
                atx,
                aty,
                cx,
                defaults,
                bg,
                0 as ::core::ffi::c_int,
            );
            if cx == ex {
                break '_out;
            } else {
                atx = atx.wrapping_add(cx);
                px = px.wrapping_add(cx);
                nx = nx.wrapping_sub(cx);
            }
        }
        if py != 0 as u_int && atx == 0 as u_int && (*tty).cx >= (*tty).sx
            && nx == (*tty).sx
        {
            gl = grid_get_line(
                gd,
                (*gd).hsize.wrapping_add(py).wrapping_sub(1 as u_int),
            );
            if (*gl).flags as ::core::ffi::c_int & GRID_LINE_WRAPPED != 0 {
                wrapped = 1 as ::core::ffi::c_int;
            }
        }
        i = 0 as u_int;
        last_i = i;
        len = 0 as size_t;
        width = 0 as u_int;
        current_state = tty_draw_line_state::TTY_DRAW_LINE_FIRST;
        loop {
            if i == nx {
                empty = 0 as ::core::ffi::c_int;
                next_state = tty_draw_line_state::TTY_DRAW_LINE_DONE;
                gcp = &raw const grid_default_cell;
            } else {
                if i > nx {
                    fatalx(
                        b"position %u > width %u\0".as_ptr()
                            as *const ::core::ffi::c_char,
                        i,
                        nx,
                    );
                }
                if px >= ex || i >= ex.wrapping_sub(px) {
                    empty = nx.wrapping_sub(i) as ::core::ffi::c_int;
                    gcp = &raw const grid_default_cell;
                } else {
                    grid_view_get_cell(gd, px.wrapping_add(i), py, &raw mut gc);
                    empty = tty_draw_line_get_empty(
                        &raw mut gc,
                        &raw mut last,
                        nx.wrapping_sub(i),
                    ) as ::core::ffi::c_int;
                    if empty != 0 as ::core::ffi::c_int {
                        gcp = &raw mut gc;
                    } else {
                        gcp = tty_check_codeset(tty, &raw mut gc);
                        if (*gcp).flags as ::core::ffi::c_int & GRID_FLAG_SELECTED != 0 {
                            memcpy(
                                &raw mut ngc as *mut ::core::ffi::c_void,
                                gcp as *const ::core::ffi::c_void,
                                ::core::mem::size_of::<grid_cell>(),
                            );
                            if screen_select_cell(s, &raw mut ngc, gcp) != 0 {
                                gcp = &raw mut ngc;
                            }
                        }
                    }
                }
                if empty != 0 as ::core::ffi::c_int {
                    next_state = tty_draw_line_state::TTY_DRAW_LINE_EMPTY;
                } else if current_state.0 == tty_draw_line_state::TTY_DRAW_LINE_FIRST.0 {
                    next_state = tty_draw_line_state::TTY_DRAW_LINE_SAME;
                } else if grid_cells_look_equal(gcp, &raw mut last) != 0 {
                    if (*gcp).data.size as usize
                        > ::core::mem::size_of::<[::core::ffi::c_char; 1000]>()
                            .wrapping_sub(len)
                    {
                        next_state = tty_draw_line_state::TTY_DRAW_LINE_FLUSH;
                    } else {
                        next_state = tty_draw_line_state::TTY_DRAW_LINE_SAME;
                    }
                } else if current_state.0 == tty_draw_line_state::TTY_DRAW_LINE_NEW1.0 {
                    next_state = tty_draw_line_state::TTY_DRAW_LINE_NEW2;
                } else {
                    next_state = tty_draw_line_state::TTY_DRAW_LINE_NEW1;
                }
            }
            if log_get_level() != 0 as ::core::ffi::c_int {
                log_debug(
                    b"%s: cell %u empty %u, bg %u; state: current %s, next %s\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    b"tty_draw_line\0".as_ptr() as *const ::core::ffi::c_char,
                    px.wrapping_add(i),
                    empty,
                    (*gcp).bg,
                    tty_draw_line_states[current_state.0 as usize],
                    tty_draw_line_states[next_state.0 as usize],
                );
            }
            if next_state.0 != current_state.0 {
                if current_state.0 == tty_draw_line_state::TTY_DRAW_LINE_EMPTY.0 {
                    tty_attributes(tty, &raw mut last, style_ctx);
                    tty_draw_line_clear(
                        tty,
                        atx.wrapping_add(last_i),
                        aty,
                        i.wrapping_sub(last_i),
                        defaults,
                        last.bg as u_int,
                        wrapped,
                    );
                    wrapped = 0 as ::core::ffi::c_int;
                } else if next_state.0 != tty_draw_line_state::TTY_DRAW_LINE_SAME.0
                    && len != 0 as size_t
                {
                    tty_attributes(tty, &raw mut last, style_ctx);
                    if atx.wrapping_add(i).wrapping_sub(width) != 0 as u_int
                        || wrapped == 0
                    {
                        tty_cursor(tty, atx.wrapping_add(i).wrapping_sub(width), aty);
                    }
                    if !(last.attr as ::core::ffi::c_int) & GRID_ATTR_CHARSET != 0 {
                        tty_putn(
                            tty,
                            &raw mut buf as *mut ::core::ffi::c_char
                                as *const ::core::ffi::c_void,
                            len,
                            width,
                        );
                    } else {
                        j = 0 as u_int;
                        while (j as size_t) < len {
                            tty_putc(tty, buf[j as usize] as u_char);
                            j = j.wrapping_add(1);
                        }
                    }
                    len = 0 as size_t;
                    width = 0 as u_int;
                    wrapped = 0 as ::core::ffi::c_int;
                }
                last_i = i;
            }
            if next_state.0 != tty_draw_line_state::TTY_DRAW_LINE_EMPTY.0 {
                memcpy(
                    (&raw mut buf as *mut ::core::ffi::c_char).offset(len as isize)
                        as *mut ::core::ffi::c_void,
                    &raw const (*gcp).data.data as *const u_char
                        as *const ::core::ffi::c_void,
                    (*gcp).data.size as size_t,
                );
                len = len.wrapping_add((*gcp).data.size as size_t);
                width = width.wrapping_add((*gcp).data.width as u_int);
            }
            if next_state.0 == tty_draw_line_state::TTY_DRAW_LINE_DONE.0 {
                break;
            }
            current_state = next_state;
            memcpy(
                &raw mut last as *mut ::core::ffi::c_void,
                gcp as *const ::core::ffi::c_void,
                ::core::mem::size_of::<grid_cell>(),
            );
            if empty != 0 as ::core::ffi::c_int {
                i = i.wrapping_add(empty as u_int);
            } else {
                i = i.wrapping_add((*gcp).data.width as u_int);
            }
        }
    }
    (*tty).flags = (*tty).flags & !TTY_NOCURSOR | flags;
    tty_update_mode(tty, (*tty).mode, s);
}
