pub use crate::src::command::arguments::args;
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::grid::{grid_cell, utf8_data};
pub use crate::src::terminal::screen::{screen, screen_cursor_style};
pub use crate::src::terminal::screen_write::screen_write_ctx;
pub use crate::src::terminal::tty::tty;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::config::options::options;
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, window_pane};
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::terminal::hyperlinks::hyperlinks;
pub use crate::src::mux::session::session;


pub use crate::src::config::options::options_entry;

pub use crate::src::config::options::options_array_item;


pub use crate::src::command::cmd::cmd_entry;

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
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
    static mut global_options: *mut options;
    static mut global_s_options: *mut options;
    unsafe fn paste_buffer_data(
        _: *mut paste_buffer,
        _: *mut size_t,
    ) -> *const ::core::ffi::c_char;
    unsafe fn paste_get_top(_: *mut *mut ::core::ffi::c_char) -> *mut paste_buffer;
    unsafe fn format_free(_: *mut format_tree);
    unsafe fn format_add(
        _: *mut format_tree,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn format_expand_time(
        _: *mut format_tree,
        _: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn format_create_defaults(
        _: *mut cmdq_item,
        _: *mut client,
        _: *mut session,
        _: *mut winlink,
        _: *mut window_pane,
    ) -> *mut format_tree;
    unsafe fn format_create_from_state(
        _: *mut cmdq_item,
        _: *mut client,
        _: *mut cmd_find_state,
    ) -> *mut format_tree;
    unsafe fn format_draw(
        _: *mut screen_write_ctx,
        _: *const grid_cell,
        _: u_int,
        _: *const ::core::ffi::c_char,
        _: *mut style_ranges,
        _: ::core::ffi::c_int,
    );
    unsafe fn format_width(_: *const ::core::ffi::c_char) -> u_int;
    unsafe fn options_get_only(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *mut options_entry;
    unsafe fn options_array_first(_: *mut options_entry) -> *mut options_array_item;
    unsafe fn options_array_next(_: *mut options_array_item) -> *mut options_array_item;
    unsafe fn options_array_item_value(_: *mut options_array_item) -> *mut options_value;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn cmd_find_clear_state(_: *mut cmd_find_state, _: ::core::ffi::c_int);
    unsafe fn cmd_find_valid_state(_: *mut cmd_find_state) -> ::core::ffi::c_int;
    unsafe fn cmd_find_copy_state(_: *mut cmd_find_state, _: *mut cmd_find_state);
    static mut cmd_table: [*const cmd_entry; 0];
    unsafe fn key_string_lookup_key(
        _: key_code,
        _: ::core::ffi::c_int,
    ) -> *const ::core::ffi::c_char;
    unsafe fn prompt_up_history(_: *mut u_int, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn prompt_down_history(_: *mut u_int, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn prompt_add_history(_: *const ::core::ffi::c_char, _: u_int);
    static grid_default_cell: grid_cell;
    unsafe fn screen_write_clearcharacter(_: *mut screen_write_ctx, _: u_int, _: u_int);
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn screen_write_cell(_: *mut screen_write_ctx, _: *const grid_cell);
    unsafe fn screen_set_cursor_style(
        _: u_int,
        _: *mut screen_cursor_style,
        _: *mut ::core::ffi::c_int,
    );
    unsafe fn utf8_to_data(_: utf8_char, _: *mut utf8_data);
    unsafe fn utf8_set(_: *mut utf8_data, _: u_char);
    unsafe fn utf8_copy(_: *mut utf8_data, _: *const utf8_data);
    unsafe fn utf8_open(_: *mut utf8_data, _: u_char) -> utf8_state;
    unsafe fn utf8_append(_: *mut utf8_data, _: u_char) -> utf8_state;
    unsafe fn utf8_strlen(_: *const utf8_data) -> size_t;
    unsafe fn utf8_strwidth(_: *const utf8_data, _: ssize_t) -> u_int;
    unsafe fn utf8_fromcstr(_: *const ::core::ffi::c_char) -> *mut utf8_data;
    unsafe fn utf8_tocstr(_: *mut utf8_data) -> *mut ::core::ffi::c_char;
    unsafe fn utf8_cstrwidth(_: *const ::core::ffi::c_char) -> u_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn style_parse(
        _: *mut style,
        _: *const grid_cell,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn style_apply(
        _: *mut grid_cell,
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: *mut format_tree,
    );
    unsafe fn style_set(_: *mut style, _: *const grid_cell);
}
use crate::src::platform::libc_bindings::{
    free, memcpy, memmove, memset, qsort, strchr, strcmp, strlcat, strlen, strncmp,
};
pub use crate::src::platform::libc_bindings::{
    size_t, ssize_t, time_t, timeval, u_char, u_int, u_short,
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
pub struct prompt {
    pub string: *mut ::core::ffi::c_char,
    pub buffer: *mut utf8_data,
    pub state: cmd_find_state,
    pub last: *mut ::core::ffi::c_char,
    pub index: size_t,
    pub inputcb: prompt_input_cb,
    pub freecb: prompt_free_cb,
    pub data: *mut ::core::ffi::c_void,
    pub message_format: *mut ::core::ffi::c_char,
    pub keys: ::core::ffi::c_int,
    pub word_separators: *mut ::core::ffi::c_char,
    pub style: grid_cell,
    pub command_style: grid_cell,
    pub style_str: *mut ::core::ffi::c_char,
    pub command_style_str: *mut ::core::ffi::c_char,
    pub cstyle: screen_cursor_style,
    pub command_cstyle: screen_cursor_style,
    pub ccolour: ::core::ffi::c_int,
    pub command_ccolour: ::core::ffi::c_int,
    pub cmode: ::core::ffi::c_int,
    pub command_cmode: ::core::ffi::c_int,
    pub r#type: prompt_type,
    pub flags: ::core::ffi::c_int,
    pub closed: ::core::ffi::c_int,
    pub hindex: [u_int; 2],
    pub copied: *mut utf8_data,
    pub complete_list: *mut *mut ::core::ffi::c_char,
    pub complete_size: u_int,
    pub complete_display: *mut ::core::ffi::c_char,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct prompt_type(pub ::core::ffi::c_uint);
impl prompt_type {
    pub const PROMPT_TYPE_COMMAND: Self = Self(0);
    pub const PROMPT_TYPE_SEARCH: Self = Self(1);
    pub const PROMPT_TYPE_INVALID: Self = Self(255);
}
pub type prompt_free_cb = Option<unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()>;
pub type prompt_input_cb = Option<
    unsafe extern "C" fn(
        *mut ::core::ffi::c_void,
        *const ::core::ffi::c_char,
        prompt_key_result,
    ) -> prompt_result,
>;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct prompt_key_result(pub ::core::ffi::c_uint);
impl prompt_key_result {
    pub const PROMPT_KEY_NOT_HANDLED: Self = Self(0);
    pub const PROMPT_KEY_HANDLED: Self = Self(1);
    pub const PROMPT_KEY_CLOSE: Self = Self(2);
    pub const PROMPT_KEY_MOVE: Self = Self(3);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct prompt_result(pub ::core::ffi::c_uint);
impl prompt_result {
    pub const PROMPT_CONTINUE: Self = Self(0);
    pub const PROMPT_CLOSE: Self = Self(1);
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
pub type screen_write_init_ctx_cb = Option<
    unsafe extern "C" fn(*mut screen_write_ctx, *mut tty_ctx) -> (),
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_ctx {
    pub s: *mut screen,
    pub redraw_cb: tty_ctx_redraw_cb,
    pub set_client_cb: tty_ctx_set_client_cb,
    pub arg: *mut ::core::ffi::c_void,
    pub cell: *const grid_cell,
    pub flags: ::core::ffi::c_int,
    pub c2rust_unnamed: C2Rust_Unnamed_35,
    pub ocx: u_int,
    pub ocy: u_int,
    pub orupper: u_int,
    pub orlower: u_int,
    pub xoff: ::core::ffi::c_int,
    pub yoff: ::core::ffi::c_int,
    pub rxoff: ::core::ffi::c_int,
    pub ryoff: ::core::ffi::c_int,
    pub sx: u_int,
    pub sy: u_int,
    pub bg: u_int,
    pub defaults: grid_cell,
    pub style_ctx: tty_style_ctx,
    pub wox: u_int,
    pub woy: u_int,
    pub wsx: u_int,
    pub wsy: u_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct tty_style_ctx {
    pub defaults: *const grid_cell,
    pub palette: *mut colour_palette,
    pub dim: u_int,
    pub hyperlinks: *mut hyperlinks,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_35 {
    pub n: u_int,
    pub data: C2Rust_Unnamed_37,
    pub sel: C2Rust_Unnamed_36,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_36 {
    pub clip: *const ::core::ffi::c_char,
    pub data: *const ::core::ffi::c_char,
    pub size: size_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub data: *const ::core::ffi::c_char,
    pub size: size_t,
}
pub type tty_ctx_set_client_cb = Option<
    unsafe extern "C" fn(*mut tty_ctx, *mut client) -> ::core::ffi::c_int,
>;
pub type tty_ctx_redraw_cb = Option<unsafe extern "C" fn(*const tty_ctx) -> ()>;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct key_code_type(pub ::core::ffi::c_uint);
impl key_code_type {
    pub const KEYC_TYPE_UNICODE: Self = Self(0);
    pub const KEYC_TYPE_USER: Self = Self(1);
    pub const KEYC_TYPE_FUNCTION: Self = Self(2);
    pub const KEYC_TYPE_MOUSEMOVE: Self = Self(3);
    pub const KEYC_TYPE_MOUSEDOWN: Self = Self(4);
    pub const KEYC_TYPE_MOUSEUP: Self = Self(5);
    pub const KEYC_TYPE_MOUSEDRAG: Self = Self(6);
    pub const KEYC_TYPE_MOUSEDRAGEND: Self = Self(7);
    pub const KEYC_TYPE_WHEELDOWN: Self = Self(8);
    pub const KEYC_TYPE_WHEELUP: Self = Self(9);
    pub const KEYC_TYPE_SECONDCLICK: Self = Self(10);
    pub const KEYC_TYPE_DOUBLECLICK: Self = Self(11);
    pub const KEYC_TYPE_TRIPLECLICK: Self = Self(12);
    pub const KEYC_TYPE_NOTYPE: Self = Self(13);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_38(pub ::core::ffi::c_ulong);
impl C2Rust_Unnamed_38 {
    pub const KEYC_USER: Self = Self(4294967296);
    pub const KEYC_NONE: Self = Self(8589934592);
    pub const KEYC_UNKNOWN: Self = Self(8589934593);
    pub const KEYC_FOCUS_IN: Self = Self(8589934594);
    pub const KEYC_FOCUS_OUT: Self = Self(8589934595);
    pub const KEYC_ANY: Self = Self(8589934596);
    pub const KEYC_PASTE_START: Self = Self(8589934597);
    pub const KEYC_PASTE_END: Self = Self(8589934598);
    pub const KEYC_BSPACE: Self = Self(8589934599);
    pub const KEYC_F1: Self = Self(8589934600);
    pub const KEYC_F2: Self = Self(8589934601);
    pub const KEYC_F3: Self = Self(8589934602);
    pub const KEYC_F4: Self = Self(8589934603);
    pub const KEYC_F5: Self = Self(8589934604);
    pub const KEYC_F6: Self = Self(8589934605);
    pub const KEYC_F7: Self = Self(8589934606);
    pub const KEYC_F8: Self = Self(8589934607);
    pub const KEYC_F9: Self = Self(8589934608);
    pub const KEYC_F10: Self = Self(8589934609);
    pub const KEYC_F11: Self = Self(8589934610);
    pub const KEYC_F12: Self = Self(8589934611);
    pub const KEYC_IC: Self = Self(8589934612);
    pub const KEYC_DC: Self = Self(8589934613);
    pub const KEYC_HOME: Self = Self(8589934614);
    pub const KEYC_END: Self = Self(8589934615);
    pub const KEYC_NPAGE: Self = Self(8589934616);
    pub const KEYC_PPAGE: Self = Self(8589934617);
    pub const KEYC_BTAB: Self = Self(8589934618);
    pub const KEYC_UP: Self = Self(8589934619);
    pub const KEYC_DOWN: Self = Self(8589934620);
    pub const KEYC_LEFT: Self = Self(8589934621);
    pub const KEYC_RIGHT: Self = Self(8589934622);
    pub const KEYC_KP_SLASH: Self = Self(8589934623);
    pub const KEYC_KP_STAR: Self = Self(8589934624);
    pub const KEYC_KP_MINUS: Self = Self(8589934625);
    pub const KEYC_KP_SEVEN: Self = Self(8589934626);
    pub const KEYC_KP_EIGHT: Self = Self(8589934627);
    pub const KEYC_KP_NINE: Self = Self(8589934628);
    pub const KEYC_KP_PLUS: Self = Self(8589934629);
    pub const KEYC_KP_FOUR: Self = Self(8589934630);
    pub const KEYC_KP_FIVE: Self = Self(8589934631);
    pub const KEYC_KP_SIX: Self = Self(8589934632);
    pub const KEYC_KP_ONE: Self = Self(8589934633);
    pub const KEYC_KP_TWO: Self = Self(8589934634);
    pub const KEYC_KP_THREE: Self = Self(8589934635);
    pub const KEYC_KP_ENTER: Self = Self(8589934636);
    pub const KEYC_KP_ZERO: Self = Self(8589934637);
    pub const KEYC_KP_PERIOD: Self = Self(8589934638);
    pub const KEYC_REPORT_DARK_THEME: Self = Self(8589934639);
    pub const KEYC_REPORT_LIGHT_THEME: Self = Self(8589934640);
    pub const KEYC_MOUSE: Self = Self(8589934641);
    pub const KEYC_DRAGGING: Self = Self(8589934642);
    pub const KEYC_DOUBLECLICK: Self = Self(8589934643);
    pub const KEYC_MOUSEMOVE_PANE: Self = Self(12884901888);
    pub const KEYC_MOUSEMOVE1_PANE: Self = Self(12884902144);
    pub const KEYC_MOUSEMOVE2_PANE: Self = Self(12884902400);
    pub const KEYC_MOUSEMOVE3_PANE: Self = Self(12884902656);
    pub const KEYC_MOUSEMOVE6_PANE: Self = Self(12884903424);
    pub const KEYC_MOUSEMOVE7_PANE: Self = Self(12884903680);
    pub const KEYC_MOUSEMOVE8_PANE: Self = Self(12884903936);
    pub const KEYC_MOUSEMOVE9_PANE: Self = Self(12884904192);
    pub const KEYC_MOUSEMOVE10_PANE: Self = Self(12884904448);
    pub const KEYC_MOUSEMOVE11_PANE: Self = Self(12884904704);
    pub const KEYC_MOUSEMOVE_STATUS: Self = Self(12884901889);
    pub const KEYC_MOUSEMOVE1_STATUS: Self = Self(12884902145);
    pub const KEYC_MOUSEMOVE2_STATUS: Self = Self(12884902401);
    pub const KEYC_MOUSEMOVE3_STATUS: Self = Self(12884902657);
    pub const KEYC_MOUSEMOVE6_STATUS: Self = Self(12884903425);
    pub const KEYC_MOUSEMOVE7_STATUS: Self = Self(12884903681);
    pub const KEYC_MOUSEMOVE8_STATUS: Self = Self(12884903937);
    pub const KEYC_MOUSEMOVE9_STATUS: Self = Self(12884904193);
    pub const KEYC_MOUSEMOVE10_STATUS: Self = Self(12884904449);
    pub const KEYC_MOUSEMOVE11_STATUS: Self = Self(12884904705);
    pub const KEYC_MOUSEMOVE_STATUS_LEFT: Self = Self(12884901890);
    pub const KEYC_MOUSEMOVE1_STATUS_LEFT: Self = Self(12884902146);
    pub const KEYC_MOUSEMOVE2_STATUS_LEFT: Self = Self(12884902402);
    pub const KEYC_MOUSEMOVE3_STATUS_LEFT: Self = Self(12884902658);
    pub const KEYC_MOUSEMOVE6_STATUS_LEFT: Self = Self(12884903426);
    pub const KEYC_MOUSEMOVE7_STATUS_LEFT: Self = Self(12884903682);
    pub const KEYC_MOUSEMOVE8_STATUS_LEFT: Self = Self(12884903938);
    pub const KEYC_MOUSEMOVE9_STATUS_LEFT: Self = Self(12884904194);
    pub const KEYC_MOUSEMOVE10_STATUS_LEFT: Self = Self(12884904450);
    pub const KEYC_MOUSEMOVE11_STATUS_LEFT: Self = Self(12884904706);
    pub const KEYC_MOUSEMOVE_STATUS_RIGHT: Self = Self(12884901891);
    pub const KEYC_MOUSEMOVE1_STATUS_RIGHT: Self = Self(12884902147);
    pub const KEYC_MOUSEMOVE2_STATUS_RIGHT: Self = Self(12884902403);
    pub const KEYC_MOUSEMOVE3_STATUS_RIGHT: Self = Self(12884902659);
    pub const KEYC_MOUSEMOVE6_STATUS_RIGHT: Self = Self(12884903427);
    pub const KEYC_MOUSEMOVE7_STATUS_RIGHT: Self = Self(12884903683);
    pub const KEYC_MOUSEMOVE8_STATUS_RIGHT: Self = Self(12884903939);
    pub const KEYC_MOUSEMOVE9_STATUS_RIGHT: Self = Self(12884904195);
    pub const KEYC_MOUSEMOVE10_STATUS_RIGHT: Self = Self(12884904451);
    pub const KEYC_MOUSEMOVE11_STATUS_RIGHT: Self = Self(12884904707);
    pub const KEYC_MOUSEMOVE_STATUS_DEFAULT: Self = Self(12884901892);
    pub const KEYC_MOUSEMOVE1_STATUS_DEFAULT: Self = Self(12884902148);
    pub const KEYC_MOUSEMOVE2_STATUS_DEFAULT: Self = Self(12884902404);
    pub const KEYC_MOUSEMOVE3_STATUS_DEFAULT: Self = Self(12884902660);
    pub const KEYC_MOUSEMOVE6_STATUS_DEFAULT: Self = Self(12884903428);
    pub const KEYC_MOUSEMOVE7_STATUS_DEFAULT: Self = Self(12884903684);
    pub const KEYC_MOUSEMOVE8_STATUS_DEFAULT: Self = Self(12884903940);
    pub const KEYC_MOUSEMOVE9_STATUS_DEFAULT: Self = Self(12884904196);
    pub const KEYC_MOUSEMOVE10_STATUS_DEFAULT: Self = Self(12884904452);
    pub const KEYC_MOUSEMOVE11_STATUS_DEFAULT: Self = Self(12884904708);
    pub const KEYC_MOUSEMOVE_BORDER: Self = Self(12884901893);
    pub const KEYC_MOUSEMOVE1_BORDER: Self = Self(12884902149);
    pub const KEYC_MOUSEMOVE2_BORDER: Self = Self(12884902405);
    pub const KEYC_MOUSEMOVE3_BORDER: Self = Self(12884902661);
    pub const KEYC_MOUSEMOVE6_BORDER: Self = Self(12884903429);
    pub const KEYC_MOUSEMOVE7_BORDER: Self = Self(12884903685);
    pub const KEYC_MOUSEMOVE8_BORDER: Self = Self(12884903941);
    pub const KEYC_MOUSEMOVE9_BORDER: Self = Self(12884904197);
    pub const KEYC_MOUSEMOVE10_BORDER: Self = Self(12884904453);
    pub const KEYC_MOUSEMOVE11_BORDER: Self = Self(12884904709);
    pub const KEYC_MOUSEMOVE_SCROLLBAR_UP: Self = Self(12884901894);
    pub const KEYC_MOUSEMOVE1_SCROLLBAR_UP: Self = Self(12884902150);
    pub const KEYC_MOUSEMOVE2_SCROLLBAR_UP: Self = Self(12884902406);
    pub const KEYC_MOUSEMOVE3_SCROLLBAR_UP: Self = Self(12884902662);
    pub const KEYC_MOUSEMOVE6_SCROLLBAR_UP: Self = Self(12884903430);
    pub const KEYC_MOUSEMOVE7_SCROLLBAR_UP: Self = Self(12884903686);
    pub const KEYC_MOUSEMOVE8_SCROLLBAR_UP: Self = Self(12884903942);
    pub const KEYC_MOUSEMOVE9_SCROLLBAR_UP: Self = Self(12884904198);
    pub const KEYC_MOUSEMOVE10_SCROLLBAR_UP: Self = Self(12884904454);
    pub const KEYC_MOUSEMOVE11_SCROLLBAR_UP: Self = Self(12884904710);
    pub const KEYC_MOUSEMOVE_SCROLLBAR_SLIDER: Self = Self(12884901895);
    pub const KEYC_MOUSEMOVE1_SCROLLBAR_SLIDER: Self = Self(12884902151);
    pub const KEYC_MOUSEMOVE2_SCROLLBAR_SLIDER: Self = Self(12884902407);
    pub const KEYC_MOUSEMOVE3_SCROLLBAR_SLIDER: Self = Self(12884902663);
    pub const KEYC_MOUSEMOVE6_SCROLLBAR_SLIDER: Self = Self(12884903431);
    pub const KEYC_MOUSEMOVE7_SCROLLBAR_SLIDER: Self = Self(12884903687);
    pub const KEYC_MOUSEMOVE8_SCROLLBAR_SLIDER: Self = Self(12884903943);
    pub const KEYC_MOUSEMOVE9_SCROLLBAR_SLIDER: Self = Self(12884904199);
    pub const KEYC_MOUSEMOVE10_SCROLLBAR_SLIDER: Self = Self(12884904455);
    pub const KEYC_MOUSEMOVE11_SCROLLBAR_SLIDER: Self = Self(12884904711);
    pub const KEYC_MOUSEMOVE_SCROLLBAR_DOWN: Self = Self(12884901896);
    pub const KEYC_MOUSEMOVE1_SCROLLBAR_DOWN: Self = Self(12884902152);
    pub const KEYC_MOUSEMOVE2_SCROLLBAR_DOWN: Self = Self(12884902408);
    pub const KEYC_MOUSEMOVE3_SCROLLBAR_DOWN: Self = Self(12884902664);
    pub const KEYC_MOUSEMOVE6_SCROLLBAR_DOWN: Self = Self(12884903432);
    pub const KEYC_MOUSEMOVE7_SCROLLBAR_DOWN: Self = Self(12884903688);
    pub const KEYC_MOUSEMOVE8_SCROLLBAR_DOWN: Self = Self(12884903944);
    pub const KEYC_MOUSEMOVE9_SCROLLBAR_DOWN: Self = Self(12884904200);
    pub const KEYC_MOUSEMOVE10_SCROLLBAR_DOWN: Self = Self(12884904456);
    pub const KEYC_MOUSEMOVE11_SCROLLBAR_DOWN: Self = Self(12884904712);
    pub const KEYC_MOUSEMOVE_EMPTY: Self = Self(12884901897);
    pub const KEYC_MOUSEMOVE1_EMPTY: Self = Self(12884902153);
    pub const KEYC_MOUSEMOVE2_EMPTY: Self = Self(12884902409);
    pub const KEYC_MOUSEMOVE3_EMPTY: Self = Self(12884902665);
    pub const KEYC_MOUSEMOVE6_EMPTY: Self = Self(12884903433);
    pub const KEYC_MOUSEMOVE7_EMPTY: Self = Self(12884903689);
    pub const KEYC_MOUSEMOVE8_EMPTY: Self = Self(12884903945);
    pub const KEYC_MOUSEMOVE9_EMPTY: Self = Self(12884904201);
    pub const KEYC_MOUSEMOVE10_EMPTY: Self = Self(12884904457);
    pub const KEYC_MOUSEMOVE11_EMPTY: Self = Self(12884904713);
    pub const KEYC_MOUSEMOVE_CONTROL0: Self = Self(12884901898);
    pub const KEYC_MOUSEMOVE1_CONTROL0: Self = Self(12884902154);
    pub const KEYC_MOUSEMOVE2_CONTROL0: Self = Self(12884902410);
    pub const KEYC_MOUSEMOVE3_CONTROL0: Self = Self(12884902666);
    pub const KEYC_MOUSEMOVE6_CONTROL0: Self = Self(12884903434);
    pub const KEYC_MOUSEMOVE7_CONTROL0: Self = Self(12884903690);
    pub const KEYC_MOUSEMOVE8_CONTROL0: Self = Self(12884903946);
    pub const KEYC_MOUSEMOVE9_CONTROL0: Self = Self(12884904202);
    pub const KEYC_MOUSEMOVE10_CONTROL0: Self = Self(12884904458);
    pub const KEYC_MOUSEMOVE11_CONTROL0: Self = Self(12884904714);
    pub const KEYC_MOUSEMOVE_CONTROL1: Self = Self(12884901899);
    pub const KEYC_MOUSEMOVE1_CONTROL1: Self = Self(12884902155);
    pub const KEYC_MOUSEMOVE2_CONTROL1: Self = Self(12884902411);
    pub const KEYC_MOUSEMOVE3_CONTROL1: Self = Self(12884902667);
    pub const KEYC_MOUSEMOVE6_CONTROL1: Self = Self(12884903435);
    pub const KEYC_MOUSEMOVE7_CONTROL1: Self = Self(12884903691);
    pub const KEYC_MOUSEMOVE8_CONTROL1: Self = Self(12884903947);
    pub const KEYC_MOUSEMOVE9_CONTROL1: Self = Self(12884904203);
    pub const KEYC_MOUSEMOVE10_CONTROL1: Self = Self(12884904459);
    pub const KEYC_MOUSEMOVE11_CONTROL1: Self = Self(12884904715);
    pub const KEYC_MOUSEMOVE_CONTROL2: Self = Self(12884901900);
    pub const KEYC_MOUSEMOVE1_CONTROL2: Self = Self(12884902156);
    pub const KEYC_MOUSEMOVE2_CONTROL2: Self = Self(12884902412);
    pub const KEYC_MOUSEMOVE3_CONTROL2: Self = Self(12884902668);
    pub const KEYC_MOUSEMOVE6_CONTROL2: Self = Self(12884903436);
    pub const KEYC_MOUSEMOVE7_CONTROL2: Self = Self(12884903692);
    pub const KEYC_MOUSEMOVE8_CONTROL2: Self = Self(12884903948);
    pub const KEYC_MOUSEMOVE9_CONTROL2: Self = Self(12884904204);
    pub const KEYC_MOUSEMOVE10_CONTROL2: Self = Self(12884904460);
    pub const KEYC_MOUSEMOVE11_CONTROL2: Self = Self(12884904716);
    pub const KEYC_MOUSEMOVE_CONTROL3: Self = Self(12884901901);
    pub const KEYC_MOUSEMOVE1_CONTROL3: Self = Self(12884902157);
    pub const KEYC_MOUSEMOVE2_CONTROL3: Self = Self(12884902413);
    pub const KEYC_MOUSEMOVE3_CONTROL3: Self = Self(12884902669);
    pub const KEYC_MOUSEMOVE6_CONTROL3: Self = Self(12884903437);
    pub const KEYC_MOUSEMOVE7_CONTROL3: Self = Self(12884903693);
    pub const KEYC_MOUSEMOVE8_CONTROL3: Self = Self(12884903949);
    pub const KEYC_MOUSEMOVE9_CONTROL3: Self = Self(12884904205);
    pub const KEYC_MOUSEMOVE10_CONTROL3: Self = Self(12884904461);
    pub const KEYC_MOUSEMOVE11_CONTROL3: Self = Self(12884904717);
    pub const KEYC_MOUSEMOVE_CONTROL4: Self = Self(12884901902);
    pub const KEYC_MOUSEMOVE1_CONTROL4: Self = Self(12884902158);
    pub const KEYC_MOUSEMOVE2_CONTROL4: Self = Self(12884902414);
    pub const KEYC_MOUSEMOVE3_CONTROL4: Self = Self(12884902670);
    pub const KEYC_MOUSEMOVE6_CONTROL4: Self = Self(12884903438);
    pub const KEYC_MOUSEMOVE7_CONTROL4: Self = Self(12884903694);
    pub const KEYC_MOUSEMOVE8_CONTROL4: Self = Self(12884903950);
    pub const KEYC_MOUSEMOVE9_CONTROL4: Self = Self(12884904206);
    pub const KEYC_MOUSEMOVE10_CONTROL4: Self = Self(12884904462);
    pub const KEYC_MOUSEMOVE11_CONTROL4: Self = Self(12884904718);
    pub const KEYC_MOUSEMOVE_CONTROL5: Self = Self(12884901903);
    pub const KEYC_MOUSEMOVE1_CONTROL5: Self = Self(12884902159);
    pub const KEYC_MOUSEMOVE2_CONTROL5: Self = Self(12884902415);
    pub const KEYC_MOUSEMOVE3_CONTROL5: Self = Self(12884902671);
    pub const KEYC_MOUSEMOVE6_CONTROL5: Self = Self(12884903439);
    pub const KEYC_MOUSEMOVE7_CONTROL5: Self = Self(12884903695);
    pub const KEYC_MOUSEMOVE8_CONTROL5: Self = Self(12884903951);
    pub const KEYC_MOUSEMOVE9_CONTROL5: Self = Self(12884904207);
    pub const KEYC_MOUSEMOVE10_CONTROL5: Self = Self(12884904463);
    pub const KEYC_MOUSEMOVE11_CONTROL5: Self = Self(12884904719);
    pub const KEYC_MOUSEMOVE_CONTROL6: Self = Self(12884901904);
    pub const KEYC_MOUSEMOVE1_CONTROL6: Self = Self(12884902160);
    pub const KEYC_MOUSEMOVE2_CONTROL6: Self = Self(12884902416);
    pub const KEYC_MOUSEMOVE3_CONTROL6: Self = Self(12884902672);
    pub const KEYC_MOUSEMOVE6_CONTROL6: Self = Self(12884903440);
    pub const KEYC_MOUSEMOVE7_CONTROL6: Self = Self(12884903696);
    pub const KEYC_MOUSEMOVE8_CONTROL6: Self = Self(12884903952);
    pub const KEYC_MOUSEMOVE9_CONTROL6: Self = Self(12884904208);
    pub const KEYC_MOUSEMOVE10_CONTROL6: Self = Self(12884904464);
    pub const KEYC_MOUSEMOVE11_CONTROL6: Self = Self(12884904720);
    pub const KEYC_MOUSEMOVE_CONTROL7: Self = Self(12884901905);
    pub const KEYC_MOUSEMOVE1_CONTROL7: Self = Self(12884902161);
    pub const KEYC_MOUSEMOVE2_CONTROL7: Self = Self(12884902417);
    pub const KEYC_MOUSEMOVE3_CONTROL7: Self = Self(12884902673);
    pub const KEYC_MOUSEMOVE6_CONTROL7: Self = Self(12884903441);
    pub const KEYC_MOUSEMOVE7_CONTROL7: Self = Self(12884903697);
    pub const KEYC_MOUSEMOVE8_CONTROL7: Self = Self(12884903953);
    pub const KEYC_MOUSEMOVE9_CONTROL7: Self = Self(12884904209);
    pub const KEYC_MOUSEMOVE10_CONTROL7: Self = Self(12884904465);
    pub const KEYC_MOUSEMOVE11_CONTROL7: Self = Self(12884904721);
    pub const KEYC_MOUSEMOVE_CONTROL8: Self = Self(12884901906);
    pub const KEYC_MOUSEMOVE1_CONTROL8: Self = Self(12884902162);
    pub const KEYC_MOUSEMOVE2_CONTROL8: Self = Self(12884902418);
    pub const KEYC_MOUSEMOVE3_CONTROL8: Self = Self(12884902674);
    pub const KEYC_MOUSEMOVE6_CONTROL8: Self = Self(12884903442);
    pub const KEYC_MOUSEMOVE7_CONTROL8: Self = Self(12884903698);
    pub const KEYC_MOUSEMOVE8_CONTROL8: Self = Self(12884903954);
    pub const KEYC_MOUSEMOVE9_CONTROL8: Self = Self(12884904210);
    pub const KEYC_MOUSEMOVE10_CONTROL8: Self = Self(12884904466);
    pub const KEYC_MOUSEMOVE11_CONTROL8: Self = Self(12884904722);
    pub const KEYC_MOUSEMOVE_CONTROL9: Self = Self(12884901907);
    pub const KEYC_MOUSEMOVE1_CONTROL9: Self = Self(12884902163);
    pub const KEYC_MOUSEMOVE2_CONTROL9: Self = Self(12884902419);
    pub const KEYC_MOUSEMOVE3_CONTROL9: Self = Self(12884902675);
    pub const KEYC_MOUSEMOVE6_CONTROL9: Self = Self(12884903443);
    pub const KEYC_MOUSEMOVE7_CONTROL9: Self = Self(12884903699);
    pub const KEYC_MOUSEMOVE8_CONTROL9: Self = Self(12884903955);
    pub const KEYC_MOUSEMOVE9_CONTROL9: Self = Self(12884904211);
    pub const KEYC_MOUSEMOVE10_CONTROL9: Self = Self(12884904467);
    pub const KEYC_MOUSEMOVE11_CONTROL9: Self = Self(12884904723);
    pub const KEYC_WHEELDOWN_PANE: Self = Self(34359738368);
    pub const KEYC_WHEELDOWN1_PANE: Self = Self(34359738624);
    pub const KEYC_WHEELDOWN2_PANE: Self = Self(34359738880);
    pub const KEYC_WHEELDOWN3_PANE: Self = Self(34359739136);
    pub const KEYC_WHEELDOWN6_PANE: Self = Self(34359739904);
    pub const KEYC_WHEELDOWN7_PANE: Self = Self(34359740160);
    pub const KEYC_WHEELDOWN8_PANE: Self = Self(34359740416);
    pub const KEYC_WHEELDOWN9_PANE: Self = Self(34359740672);
    pub const KEYC_WHEELDOWN10_PANE: Self = Self(34359740928);
    pub const KEYC_WHEELDOWN11_PANE: Self = Self(34359741184);
    pub const KEYC_WHEELDOWN_STATUS: Self = Self(34359738369);
    pub const KEYC_WHEELDOWN1_STATUS: Self = Self(34359738625);
    pub const KEYC_WHEELDOWN2_STATUS: Self = Self(34359738881);
    pub const KEYC_WHEELDOWN3_STATUS: Self = Self(34359739137);
    pub const KEYC_WHEELDOWN6_STATUS: Self = Self(34359739905);
    pub const KEYC_WHEELDOWN7_STATUS: Self = Self(34359740161);
    pub const KEYC_WHEELDOWN8_STATUS: Self = Self(34359740417);
    pub const KEYC_WHEELDOWN9_STATUS: Self = Self(34359740673);
    pub const KEYC_WHEELDOWN10_STATUS: Self = Self(34359740929);
    pub const KEYC_WHEELDOWN11_STATUS: Self = Self(34359741185);
    pub const KEYC_WHEELDOWN_STATUS_LEFT: Self = Self(34359738370);
    pub const KEYC_WHEELDOWN1_STATUS_LEFT: Self = Self(34359738626);
    pub const KEYC_WHEELDOWN2_STATUS_LEFT: Self = Self(34359738882);
    pub const KEYC_WHEELDOWN3_STATUS_LEFT: Self = Self(34359739138);
    pub const KEYC_WHEELDOWN6_STATUS_LEFT: Self = Self(34359739906);
    pub const KEYC_WHEELDOWN7_STATUS_LEFT: Self = Self(34359740162);
    pub const KEYC_WHEELDOWN8_STATUS_LEFT: Self = Self(34359740418);
    pub const KEYC_WHEELDOWN9_STATUS_LEFT: Self = Self(34359740674);
    pub const KEYC_WHEELDOWN10_STATUS_LEFT: Self = Self(34359740930);
    pub const KEYC_WHEELDOWN11_STATUS_LEFT: Self = Self(34359741186);
    pub const KEYC_WHEELDOWN_STATUS_RIGHT: Self = Self(34359738371);
    pub const KEYC_WHEELDOWN1_STATUS_RIGHT: Self = Self(34359738627);
    pub const KEYC_WHEELDOWN2_STATUS_RIGHT: Self = Self(34359738883);
    pub const KEYC_WHEELDOWN3_STATUS_RIGHT: Self = Self(34359739139);
    pub const KEYC_WHEELDOWN6_STATUS_RIGHT: Self = Self(34359739907);
    pub const KEYC_WHEELDOWN7_STATUS_RIGHT: Self = Self(34359740163);
    pub const KEYC_WHEELDOWN8_STATUS_RIGHT: Self = Self(34359740419);
    pub const KEYC_WHEELDOWN9_STATUS_RIGHT: Self = Self(34359740675);
    pub const KEYC_WHEELDOWN10_STATUS_RIGHT: Self = Self(34359740931);
    pub const KEYC_WHEELDOWN11_STATUS_RIGHT: Self = Self(34359741187);
    pub const KEYC_WHEELDOWN_STATUS_DEFAULT: Self = Self(34359738372);
    pub const KEYC_WHEELDOWN1_STATUS_DEFAULT: Self = Self(34359738628);
    pub const KEYC_WHEELDOWN2_STATUS_DEFAULT: Self = Self(34359738884);
    pub const KEYC_WHEELDOWN3_STATUS_DEFAULT: Self = Self(34359739140);
    pub const KEYC_WHEELDOWN6_STATUS_DEFAULT: Self = Self(34359739908);
    pub const KEYC_WHEELDOWN7_STATUS_DEFAULT: Self = Self(34359740164);
    pub const KEYC_WHEELDOWN8_STATUS_DEFAULT: Self = Self(34359740420);
    pub const KEYC_WHEELDOWN9_STATUS_DEFAULT: Self = Self(34359740676);
    pub const KEYC_WHEELDOWN10_STATUS_DEFAULT: Self = Self(34359740932);
    pub const KEYC_WHEELDOWN11_STATUS_DEFAULT: Self = Self(34359741188);
    pub const KEYC_WHEELDOWN_BORDER: Self = Self(34359738373);
    pub const KEYC_WHEELDOWN1_BORDER: Self = Self(34359738629);
    pub const KEYC_WHEELDOWN2_BORDER: Self = Self(34359738885);
    pub const KEYC_WHEELDOWN3_BORDER: Self = Self(34359739141);
    pub const KEYC_WHEELDOWN6_BORDER: Self = Self(34359739909);
    pub const KEYC_WHEELDOWN7_BORDER: Self = Self(34359740165);
    pub const KEYC_WHEELDOWN8_BORDER: Self = Self(34359740421);
    pub const KEYC_WHEELDOWN9_BORDER: Self = Self(34359740677);
    pub const KEYC_WHEELDOWN10_BORDER: Self = Self(34359740933);
    pub const KEYC_WHEELDOWN11_BORDER: Self = Self(34359741189);
    pub const KEYC_WHEELDOWN_SCROLLBAR_UP: Self = Self(34359738374);
    pub const KEYC_WHEELDOWN1_SCROLLBAR_UP: Self = Self(34359738630);
    pub const KEYC_WHEELDOWN2_SCROLLBAR_UP: Self = Self(34359738886);
    pub const KEYC_WHEELDOWN3_SCROLLBAR_UP: Self = Self(34359739142);
    pub const KEYC_WHEELDOWN6_SCROLLBAR_UP: Self = Self(34359739910);
    pub const KEYC_WHEELDOWN7_SCROLLBAR_UP: Self = Self(34359740166);
    pub const KEYC_WHEELDOWN8_SCROLLBAR_UP: Self = Self(34359740422);
    pub const KEYC_WHEELDOWN9_SCROLLBAR_UP: Self = Self(34359740678);
    pub const KEYC_WHEELDOWN10_SCROLLBAR_UP: Self = Self(34359740934);
    pub const KEYC_WHEELDOWN11_SCROLLBAR_UP: Self = Self(34359741190);
    pub const KEYC_WHEELDOWN_SCROLLBAR_SLIDER: Self = Self(34359738375);
    pub const KEYC_WHEELDOWN1_SCROLLBAR_SLIDER: Self = Self(34359738631);
    pub const KEYC_WHEELDOWN2_SCROLLBAR_SLIDER: Self = Self(34359738887);
    pub const KEYC_WHEELDOWN3_SCROLLBAR_SLIDER: Self = Self(34359739143);
    pub const KEYC_WHEELDOWN6_SCROLLBAR_SLIDER: Self = Self(34359739911);
    pub const KEYC_WHEELDOWN7_SCROLLBAR_SLIDER: Self = Self(34359740167);
    pub const KEYC_WHEELDOWN8_SCROLLBAR_SLIDER: Self = Self(34359740423);
    pub const KEYC_WHEELDOWN9_SCROLLBAR_SLIDER: Self = Self(34359740679);
    pub const KEYC_WHEELDOWN10_SCROLLBAR_SLIDER: Self = Self(34359740935);
    pub const KEYC_WHEELDOWN11_SCROLLBAR_SLIDER: Self = Self(34359741191);
    pub const KEYC_WHEELDOWN_SCROLLBAR_DOWN: Self = Self(34359738376);
    pub const KEYC_WHEELDOWN1_SCROLLBAR_DOWN: Self = Self(34359738632);
    pub const KEYC_WHEELDOWN2_SCROLLBAR_DOWN: Self = Self(34359738888);
    pub const KEYC_WHEELDOWN3_SCROLLBAR_DOWN: Self = Self(34359739144);
    pub const KEYC_WHEELDOWN6_SCROLLBAR_DOWN: Self = Self(34359739912);
    pub const KEYC_WHEELDOWN7_SCROLLBAR_DOWN: Self = Self(34359740168);
    pub const KEYC_WHEELDOWN8_SCROLLBAR_DOWN: Self = Self(34359740424);
    pub const KEYC_WHEELDOWN9_SCROLLBAR_DOWN: Self = Self(34359740680);
    pub const KEYC_WHEELDOWN10_SCROLLBAR_DOWN: Self = Self(34359740936);
    pub const KEYC_WHEELDOWN11_SCROLLBAR_DOWN: Self = Self(34359741192);
    pub const KEYC_WHEELDOWN_EMPTY: Self = Self(34359738377);
    pub const KEYC_WHEELDOWN1_EMPTY: Self = Self(34359738633);
    pub const KEYC_WHEELDOWN2_EMPTY: Self = Self(34359738889);
    pub const KEYC_WHEELDOWN3_EMPTY: Self = Self(34359739145);
    pub const KEYC_WHEELDOWN6_EMPTY: Self = Self(34359739913);
    pub const KEYC_WHEELDOWN7_EMPTY: Self = Self(34359740169);
    pub const KEYC_WHEELDOWN8_EMPTY: Self = Self(34359740425);
    pub const KEYC_WHEELDOWN9_EMPTY: Self = Self(34359740681);
    pub const KEYC_WHEELDOWN10_EMPTY: Self = Self(34359740937);
    pub const KEYC_WHEELDOWN11_EMPTY: Self = Self(34359741193);
    pub const KEYC_WHEELDOWN_CONTROL0: Self = Self(34359738378);
    pub const KEYC_WHEELDOWN1_CONTROL0: Self = Self(34359738634);
    pub const KEYC_WHEELDOWN2_CONTROL0: Self = Self(34359738890);
    pub const KEYC_WHEELDOWN3_CONTROL0: Self = Self(34359739146);
    pub const KEYC_WHEELDOWN6_CONTROL0: Self = Self(34359739914);
    pub const KEYC_WHEELDOWN7_CONTROL0: Self = Self(34359740170);
    pub const KEYC_WHEELDOWN8_CONTROL0: Self = Self(34359740426);
    pub const KEYC_WHEELDOWN9_CONTROL0: Self = Self(34359740682);
    pub const KEYC_WHEELDOWN10_CONTROL0: Self = Self(34359740938);
    pub const KEYC_WHEELDOWN11_CONTROL0: Self = Self(34359741194);
    pub const KEYC_WHEELDOWN_CONTROL1: Self = Self(34359738379);
    pub const KEYC_WHEELDOWN1_CONTROL1: Self = Self(34359738635);
    pub const KEYC_WHEELDOWN2_CONTROL1: Self = Self(34359738891);
    pub const KEYC_WHEELDOWN3_CONTROL1: Self = Self(34359739147);
    pub const KEYC_WHEELDOWN6_CONTROL1: Self = Self(34359739915);
    pub const KEYC_WHEELDOWN7_CONTROL1: Self = Self(34359740171);
    pub const KEYC_WHEELDOWN8_CONTROL1: Self = Self(34359740427);
    pub const KEYC_WHEELDOWN9_CONTROL1: Self = Self(34359740683);
    pub const KEYC_WHEELDOWN10_CONTROL1: Self = Self(34359740939);
    pub const KEYC_WHEELDOWN11_CONTROL1: Self = Self(34359741195);
    pub const KEYC_WHEELDOWN_CONTROL2: Self = Self(34359738380);
    pub const KEYC_WHEELDOWN1_CONTROL2: Self = Self(34359738636);
    pub const KEYC_WHEELDOWN2_CONTROL2: Self = Self(34359738892);
    pub const KEYC_WHEELDOWN3_CONTROL2: Self = Self(34359739148);
    pub const KEYC_WHEELDOWN6_CONTROL2: Self = Self(34359739916);
    pub const KEYC_WHEELDOWN7_CONTROL2: Self = Self(34359740172);
    pub const KEYC_WHEELDOWN8_CONTROL2: Self = Self(34359740428);
    pub const KEYC_WHEELDOWN9_CONTROL2: Self = Self(34359740684);
    pub const KEYC_WHEELDOWN10_CONTROL2: Self = Self(34359740940);
    pub const KEYC_WHEELDOWN11_CONTROL2: Self = Self(34359741196);
    pub const KEYC_WHEELDOWN_CONTROL3: Self = Self(34359738381);
    pub const KEYC_WHEELDOWN1_CONTROL3: Self = Self(34359738637);
    pub const KEYC_WHEELDOWN2_CONTROL3: Self = Self(34359738893);
    pub const KEYC_WHEELDOWN3_CONTROL3: Self = Self(34359739149);
    pub const KEYC_WHEELDOWN6_CONTROL3: Self = Self(34359739917);
    pub const KEYC_WHEELDOWN7_CONTROL3: Self = Self(34359740173);
    pub const KEYC_WHEELDOWN8_CONTROL3: Self = Self(34359740429);
    pub const KEYC_WHEELDOWN9_CONTROL3: Self = Self(34359740685);
    pub const KEYC_WHEELDOWN10_CONTROL3: Self = Self(34359740941);
    pub const KEYC_WHEELDOWN11_CONTROL3: Self = Self(34359741197);
    pub const KEYC_WHEELDOWN_CONTROL4: Self = Self(34359738382);
    pub const KEYC_WHEELDOWN1_CONTROL4: Self = Self(34359738638);
    pub const KEYC_WHEELDOWN2_CONTROL4: Self = Self(34359738894);
    pub const KEYC_WHEELDOWN3_CONTROL4: Self = Self(34359739150);
    pub const KEYC_WHEELDOWN6_CONTROL4: Self = Self(34359739918);
    pub const KEYC_WHEELDOWN7_CONTROL4: Self = Self(34359740174);
    pub const KEYC_WHEELDOWN8_CONTROL4: Self = Self(34359740430);
    pub const KEYC_WHEELDOWN9_CONTROL4: Self = Self(34359740686);
    pub const KEYC_WHEELDOWN10_CONTROL4: Self = Self(34359740942);
    pub const KEYC_WHEELDOWN11_CONTROL4: Self = Self(34359741198);
    pub const KEYC_WHEELDOWN_CONTROL5: Self = Self(34359738383);
    pub const KEYC_WHEELDOWN1_CONTROL5: Self = Self(34359738639);
    pub const KEYC_WHEELDOWN2_CONTROL5: Self = Self(34359738895);
    pub const KEYC_WHEELDOWN3_CONTROL5: Self = Self(34359739151);
    pub const KEYC_WHEELDOWN6_CONTROL5: Self = Self(34359739919);
    pub const KEYC_WHEELDOWN7_CONTROL5: Self = Self(34359740175);
    pub const KEYC_WHEELDOWN8_CONTROL5: Self = Self(34359740431);
    pub const KEYC_WHEELDOWN9_CONTROL5: Self = Self(34359740687);
    pub const KEYC_WHEELDOWN10_CONTROL5: Self = Self(34359740943);
    pub const KEYC_WHEELDOWN11_CONTROL5: Self = Self(34359741199);
    pub const KEYC_WHEELDOWN_CONTROL6: Self = Self(34359738384);
    pub const KEYC_WHEELDOWN1_CONTROL6: Self = Self(34359738640);
    pub const KEYC_WHEELDOWN2_CONTROL6: Self = Self(34359738896);
    pub const KEYC_WHEELDOWN3_CONTROL6: Self = Self(34359739152);
    pub const KEYC_WHEELDOWN6_CONTROL6: Self = Self(34359739920);
    pub const KEYC_WHEELDOWN7_CONTROL6: Self = Self(34359740176);
    pub const KEYC_WHEELDOWN8_CONTROL6: Self = Self(34359740432);
    pub const KEYC_WHEELDOWN9_CONTROL6: Self = Self(34359740688);
    pub const KEYC_WHEELDOWN10_CONTROL6: Self = Self(34359740944);
    pub const KEYC_WHEELDOWN11_CONTROL6: Self = Self(34359741200);
    pub const KEYC_WHEELDOWN_CONTROL7: Self = Self(34359738385);
    pub const KEYC_WHEELDOWN1_CONTROL7: Self = Self(34359738641);
    pub const KEYC_WHEELDOWN2_CONTROL7: Self = Self(34359738897);
    pub const KEYC_WHEELDOWN3_CONTROL7: Self = Self(34359739153);
    pub const KEYC_WHEELDOWN6_CONTROL7: Self = Self(34359739921);
    pub const KEYC_WHEELDOWN7_CONTROL7: Self = Self(34359740177);
    pub const KEYC_WHEELDOWN8_CONTROL7: Self = Self(34359740433);
    pub const KEYC_WHEELDOWN9_CONTROL7: Self = Self(34359740689);
    pub const KEYC_WHEELDOWN10_CONTROL7: Self = Self(34359740945);
    pub const KEYC_WHEELDOWN11_CONTROL7: Self = Self(34359741201);
    pub const KEYC_WHEELDOWN_CONTROL8: Self = Self(34359738386);
    pub const KEYC_WHEELDOWN1_CONTROL8: Self = Self(34359738642);
    pub const KEYC_WHEELDOWN2_CONTROL8: Self = Self(34359738898);
    pub const KEYC_WHEELDOWN3_CONTROL8: Self = Self(34359739154);
    pub const KEYC_WHEELDOWN6_CONTROL8: Self = Self(34359739922);
    pub const KEYC_WHEELDOWN7_CONTROL8: Self = Self(34359740178);
    pub const KEYC_WHEELDOWN8_CONTROL8: Self = Self(34359740434);
    pub const KEYC_WHEELDOWN9_CONTROL8: Self = Self(34359740690);
    pub const KEYC_WHEELDOWN10_CONTROL8: Self = Self(34359740946);
    pub const KEYC_WHEELDOWN11_CONTROL8: Self = Self(34359741202);
    pub const KEYC_WHEELDOWN_CONTROL9: Self = Self(34359738387);
    pub const KEYC_WHEELDOWN1_CONTROL9: Self = Self(34359738643);
    pub const KEYC_WHEELDOWN2_CONTROL9: Self = Self(34359738899);
    pub const KEYC_WHEELDOWN3_CONTROL9: Self = Self(34359739155);
    pub const KEYC_WHEELDOWN6_CONTROL9: Self = Self(34359739923);
    pub const KEYC_WHEELDOWN7_CONTROL9: Self = Self(34359740179);
    pub const KEYC_WHEELDOWN8_CONTROL9: Self = Self(34359740435);
    pub const KEYC_WHEELDOWN9_CONTROL9: Self = Self(34359740691);
    pub const KEYC_WHEELDOWN10_CONTROL9: Self = Self(34359740947);
    pub const KEYC_WHEELDOWN11_CONTROL9: Self = Self(34359741203);
    pub const KEYC_WHEELUP_PANE: Self = Self(38654705664);
    pub const KEYC_WHEELUP1_PANE: Self = Self(38654705920);
    pub const KEYC_WHEELUP2_PANE: Self = Self(38654706176);
    pub const KEYC_WHEELUP3_PANE: Self = Self(38654706432);
    pub const KEYC_WHEELUP6_PANE: Self = Self(38654707200);
    pub const KEYC_WHEELUP7_PANE: Self = Self(38654707456);
    pub const KEYC_WHEELUP8_PANE: Self = Self(38654707712);
    pub const KEYC_WHEELUP9_PANE: Self = Self(38654707968);
    pub const KEYC_WHEELUP10_PANE: Self = Self(38654708224);
    pub const KEYC_WHEELUP11_PANE: Self = Self(38654708480);
    pub const KEYC_WHEELUP_STATUS: Self = Self(38654705665);
    pub const KEYC_WHEELUP1_STATUS: Self = Self(38654705921);
    pub const KEYC_WHEELUP2_STATUS: Self = Self(38654706177);
    pub const KEYC_WHEELUP3_STATUS: Self = Self(38654706433);
    pub const KEYC_WHEELUP6_STATUS: Self = Self(38654707201);
    pub const KEYC_WHEELUP7_STATUS: Self = Self(38654707457);
    pub const KEYC_WHEELUP8_STATUS: Self = Self(38654707713);
    pub const KEYC_WHEELUP9_STATUS: Self = Self(38654707969);
    pub const KEYC_WHEELUP10_STATUS: Self = Self(38654708225);
    pub const KEYC_WHEELUP11_STATUS: Self = Self(38654708481);
    pub const KEYC_WHEELUP_STATUS_LEFT: Self = Self(38654705666);
    pub const KEYC_WHEELUP1_STATUS_LEFT: Self = Self(38654705922);
    pub const KEYC_WHEELUP2_STATUS_LEFT: Self = Self(38654706178);
    pub const KEYC_WHEELUP3_STATUS_LEFT: Self = Self(38654706434);
    pub const KEYC_WHEELUP6_STATUS_LEFT: Self = Self(38654707202);
    pub const KEYC_WHEELUP7_STATUS_LEFT: Self = Self(38654707458);
    pub const KEYC_WHEELUP8_STATUS_LEFT: Self = Self(38654707714);
    pub const KEYC_WHEELUP9_STATUS_LEFT: Self = Self(38654707970);
    pub const KEYC_WHEELUP10_STATUS_LEFT: Self = Self(38654708226);
    pub const KEYC_WHEELUP11_STATUS_LEFT: Self = Self(38654708482);
    pub const KEYC_WHEELUP_STATUS_RIGHT: Self = Self(38654705667);
    pub const KEYC_WHEELUP1_STATUS_RIGHT: Self = Self(38654705923);
    pub const KEYC_WHEELUP2_STATUS_RIGHT: Self = Self(38654706179);
    pub const KEYC_WHEELUP3_STATUS_RIGHT: Self = Self(38654706435);
    pub const KEYC_WHEELUP6_STATUS_RIGHT: Self = Self(38654707203);
    pub const KEYC_WHEELUP7_STATUS_RIGHT: Self = Self(38654707459);
    pub const KEYC_WHEELUP8_STATUS_RIGHT: Self = Self(38654707715);
    pub const KEYC_WHEELUP9_STATUS_RIGHT: Self = Self(38654707971);
    pub const KEYC_WHEELUP10_STATUS_RIGHT: Self = Self(38654708227);
    pub const KEYC_WHEELUP11_STATUS_RIGHT: Self = Self(38654708483);
    pub const KEYC_WHEELUP_STATUS_DEFAULT: Self = Self(38654705668);
    pub const KEYC_WHEELUP1_STATUS_DEFAULT: Self = Self(38654705924);
    pub const KEYC_WHEELUP2_STATUS_DEFAULT: Self = Self(38654706180);
    pub const KEYC_WHEELUP3_STATUS_DEFAULT: Self = Self(38654706436);
    pub const KEYC_WHEELUP6_STATUS_DEFAULT: Self = Self(38654707204);
    pub const KEYC_WHEELUP7_STATUS_DEFAULT: Self = Self(38654707460);
    pub const KEYC_WHEELUP8_STATUS_DEFAULT: Self = Self(38654707716);
    pub const KEYC_WHEELUP9_STATUS_DEFAULT: Self = Self(38654707972);
    pub const KEYC_WHEELUP10_STATUS_DEFAULT: Self = Self(38654708228);
    pub const KEYC_WHEELUP11_STATUS_DEFAULT: Self = Self(38654708484);
    pub const KEYC_WHEELUP_BORDER: Self = Self(38654705669);
    pub const KEYC_WHEELUP1_BORDER: Self = Self(38654705925);
    pub const KEYC_WHEELUP2_BORDER: Self = Self(38654706181);
    pub const KEYC_WHEELUP3_BORDER: Self = Self(38654706437);
    pub const KEYC_WHEELUP6_BORDER: Self = Self(38654707205);
    pub const KEYC_WHEELUP7_BORDER: Self = Self(38654707461);
    pub const KEYC_WHEELUP8_BORDER: Self = Self(38654707717);
    pub const KEYC_WHEELUP9_BORDER: Self = Self(38654707973);
    pub const KEYC_WHEELUP10_BORDER: Self = Self(38654708229);
    pub const KEYC_WHEELUP11_BORDER: Self = Self(38654708485);
    pub const KEYC_WHEELUP_SCROLLBAR_UP: Self = Self(38654705670);
    pub const KEYC_WHEELUP1_SCROLLBAR_UP: Self = Self(38654705926);
    pub const KEYC_WHEELUP2_SCROLLBAR_UP: Self = Self(38654706182);
    pub const KEYC_WHEELUP3_SCROLLBAR_UP: Self = Self(38654706438);
    pub const KEYC_WHEELUP6_SCROLLBAR_UP: Self = Self(38654707206);
    pub const KEYC_WHEELUP7_SCROLLBAR_UP: Self = Self(38654707462);
    pub const KEYC_WHEELUP8_SCROLLBAR_UP: Self = Self(38654707718);
    pub const KEYC_WHEELUP9_SCROLLBAR_UP: Self = Self(38654707974);
    pub const KEYC_WHEELUP10_SCROLLBAR_UP: Self = Self(38654708230);
    pub const KEYC_WHEELUP11_SCROLLBAR_UP: Self = Self(38654708486);
    pub const KEYC_WHEELUP_SCROLLBAR_SLIDER: Self = Self(38654705671);
    pub const KEYC_WHEELUP1_SCROLLBAR_SLIDER: Self = Self(38654705927);
    pub const KEYC_WHEELUP2_SCROLLBAR_SLIDER: Self = Self(38654706183);
    pub const KEYC_WHEELUP3_SCROLLBAR_SLIDER: Self = Self(38654706439);
    pub const KEYC_WHEELUP6_SCROLLBAR_SLIDER: Self = Self(38654707207);
    pub const KEYC_WHEELUP7_SCROLLBAR_SLIDER: Self = Self(38654707463);
    pub const KEYC_WHEELUP8_SCROLLBAR_SLIDER: Self = Self(38654707719);
    pub const KEYC_WHEELUP9_SCROLLBAR_SLIDER: Self = Self(38654707975);
    pub const KEYC_WHEELUP10_SCROLLBAR_SLIDER: Self = Self(38654708231);
    pub const KEYC_WHEELUP11_SCROLLBAR_SLIDER: Self = Self(38654708487);
    pub const KEYC_WHEELUP_SCROLLBAR_DOWN: Self = Self(38654705672);
    pub const KEYC_WHEELUP1_SCROLLBAR_DOWN: Self = Self(38654705928);
    pub const KEYC_WHEELUP2_SCROLLBAR_DOWN: Self = Self(38654706184);
    pub const KEYC_WHEELUP3_SCROLLBAR_DOWN: Self = Self(38654706440);
    pub const KEYC_WHEELUP6_SCROLLBAR_DOWN: Self = Self(38654707208);
    pub const KEYC_WHEELUP7_SCROLLBAR_DOWN: Self = Self(38654707464);
    pub const KEYC_WHEELUP8_SCROLLBAR_DOWN: Self = Self(38654707720);
    pub const KEYC_WHEELUP9_SCROLLBAR_DOWN: Self = Self(38654707976);
    pub const KEYC_WHEELUP10_SCROLLBAR_DOWN: Self = Self(38654708232);
    pub const KEYC_WHEELUP11_SCROLLBAR_DOWN: Self = Self(38654708488);
    pub const KEYC_WHEELUP_EMPTY: Self = Self(38654705673);
    pub const KEYC_WHEELUP1_EMPTY: Self = Self(38654705929);
    pub const KEYC_WHEELUP2_EMPTY: Self = Self(38654706185);
    pub const KEYC_WHEELUP3_EMPTY: Self = Self(38654706441);
    pub const KEYC_WHEELUP6_EMPTY: Self = Self(38654707209);
    pub const KEYC_WHEELUP7_EMPTY: Self = Self(38654707465);
    pub const KEYC_WHEELUP8_EMPTY: Self = Self(38654707721);
    pub const KEYC_WHEELUP9_EMPTY: Self = Self(38654707977);
    pub const KEYC_WHEELUP10_EMPTY: Self = Self(38654708233);
    pub const KEYC_WHEELUP11_EMPTY: Self = Self(38654708489);
    pub const KEYC_WHEELUP_CONTROL0: Self = Self(38654705674);
    pub const KEYC_WHEELUP1_CONTROL0: Self = Self(38654705930);
    pub const KEYC_WHEELUP2_CONTROL0: Self = Self(38654706186);
    pub const KEYC_WHEELUP3_CONTROL0: Self = Self(38654706442);
    pub const KEYC_WHEELUP6_CONTROL0: Self = Self(38654707210);
    pub const KEYC_WHEELUP7_CONTROL0: Self = Self(38654707466);
    pub const KEYC_WHEELUP8_CONTROL0: Self = Self(38654707722);
    pub const KEYC_WHEELUP9_CONTROL0: Self = Self(38654707978);
    pub const KEYC_WHEELUP10_CONTROL0: Self = Self(38654708234);
    pub const KEYC_WHEELUP11_CONTROL0: Self = Self(38654708490);
    pub const KEYC_WHEELUP_CONTROL1: Self = Self(38654705675);
    pub const KEYC_WHEELUP1_CONTROL1: Self = Self(38654705931);
    pub const KEYC_WHEELUP2_CONTROL1: Self = Self(38654706187);
    pub const KEYC_WHEELUP3_CONTROL1: Self = Self(38654706443);
    pub const KEYC_WHEELUP6_CONTROL1: Self = Self(38654707211);
    pub const KEYC_WHEELUP7_CONTROL1: Self = Self(38654707467);
    pub const KEYC_WHEELUP8_CONTROL1: Self = Self(38654707723);
    pub const KEYC_WHEELUP9_CONTROL1: Self = Self(38654707979);
    pub const KEYC_WHEELUP10_CONTROL1: Self = Self(38654708235);
    pub const KEYC_WHEELUP11_CONTROL1: Self = Self(38654708491);
    pub const KEYC_WHEELUP_CONTROL2: Self = Self(38654705676);
    pub const KEYC_WHEELUP1_CONTROL2: Self = Self(38654705932);
    pub const KEYC_WHEELUP2_CONTROL2: Self = Self(38654706188);
    pub const KEYC_WHEELUP3_CONTROL2: Self = Self(38654706444);
    pub const KEYC_WHEELUP6_CONTROL2: Self = Self(38654707212);
    pub const KEYC_WHEELUP7_CONTROL2: Self = Self(38654707468);
    pub const KEYC_WHEELUP8_CONTROL2: Self = Self(38654707724);
    pub const KEYC_WHEELUP9_CONTROL2: Self = Self(38654707980);
    pub const KEYC_WHEELUP10_CONTROL2: Self = Self(38654708236);
    pub const KEYC_WHEELUP11_CONTROL2: Self = Self(38654708492);
    pub const KEYC_WHEELUP_CONTROL3: Self = Self(38654705677);
    pub const KEYC_WHEELUP1_CONTROL3: Self = Self(38654705933);
    pub const KEYC_WHEELUP2_CONTROL3: Self = Self(38654706189);
    pub const KEYC_WHEELUP3_CONTROL3: Self = Self(38654706445);
    pub const KEYC_WHEELUP6_CONTROL3: Self = Self(38654707213);
    pub const KEYC_WHEELUP7_CONTROL3: Self = Self(38654707469);
    pub const KEYC_WHEELUP8_CONTROL3: Self = Self(38654707725);
    pub const KEYC_WHEELUP9_CONTROL3: Self = Self(38654707981);
    pub const KEYC_WHEELUP10_CONTROL3: Self = Self(38654708237);
    pub const KEYC_WHEELUP11_CONTROL3: Self = Self(38654708493);
    pub const KEYC_WHEELUP_CONTROL4: Self = Self(38654705678);
    pub const KEYC_WHEELUP1_CONTROL4: Self = Self(38654705934);
    pub const KEYC_WHEELUP2_CONTROL4: Self = Self(38654706190);
    pub const KEYC_WHEELUP3_CONTROL4: Self = Self(38654706446);
    pub const KEYC_WHEELUP6_CONTROL4: Self = Self(38654707214);
    pub const KEYC_WHEELUP7_CONTROL4: Self = Self(38654707470);
    pub const KEYC_WHEELUP8_CONTROL4: Self = Self(38654707726);
    pub const KEYC_WHEELUP9_CONTROL4: Self = Self(38654707982);
    pub const KEYC_WHEELUP10_CONTROL4: Self = Self(38654708238);
    pub const KEYC_WHEELUP11_CONTROL4: Self = Self(38654708494);
    pub const KEYC_WHEELUP_CONTROL5: Self = Self(38654705679);
    pub const KEYC_WHEELUP1_CONTROL5: Self = Self(38654705935);
    pub const KEYC_WHEELUP2_CONTROL5: Self = Self(38654706191);
    pub const KEYC_WHEELUP3_CONTROL5: Self = Self(38654706447);
    pub const KEYC_WHEELUP6_CONTROL5: Self = Self(38654707215);
    pub const KEYC_WHEELUP7_CONTROL5: Self = Self(38654707471);
    pub const KEYC_WHEELUP8_CONTROL5: Self = Self(38654707727);
    pub const KEYC_WHEELUP9_CONTROL5: Self = Self(38654707983);
    pub const KEYC_WHEELUP10_CONTROL5: Self = Self(38654708239);
    pub const KEYC_WHEELUP11_CONTROL5: Self = Self(38654708495);
    pub const KEYC_WHEELUP_CONTROL6: Self = Self(38654705680);
    pub const KEYC_WHEELUP1_CONTROL6: Self = Self(38654705936);
    pub const KEYC_WHEELUP2_CONTROL6: Self = Self(38654706192);
    pub const KEYC_WHEELUP3_CONTROL6: Self = Self(38654706448);
    pub const KEYC_WHEELUP6_CONTROL6: Self = Self(38654707216);
    pub const KEYC_WHEELUP7_CONTROL6: Self = Self(38654707472);
    pub const KEYC_WHEELUP8_CONTROL6: Self = Self(38654707728);
    pub const KEYC_WHEELUP9_CONTROL6: Self = Self(38654707984);
    pub const KEYC_WHEELUP10_CONTROL6: Self = Self(38654708240);
    pub const KEYC_WHEELUP11_CONTROL6: Self = Self(38654708496);
    pub const KEYC_WHEELUP_CONTROL7: Self = Self(38654705681);
    pub const KEYC_WHEELUP1_CONTROL7: Self = Self(38654705937);
    pub const KEYC_WHEELUP2_CONTROL7: Self = Self(38654706193);
    pub const KEYC_WHEELUP3_CONTROL7: Self = Self(38654706449);
    pub const KEYC_WHEELUP6_CONTROL7: Self = Self(38654707217);
    pub const KEYC_WHEELUP7_CONTROL7: Self = Self(38654707473);
    pub const KEYC_WHEELUP8_CONTROL7: Self = Self(38654707729);
    pub const KEYC_WHEELUP9_CONTROL7: Self = Self(38654707985);
    pub const KEYC_WHEELUP10_CONTROL7: Self = Self(38654708241);
    pub const KEYC_WHEELUP11_CONTROL7: Self = Self(38654708497);
    pub const KEYC_WHEELUP_CONTROL8: Self = Self(38654705682);
    pub const KEYC_WHEELUP1_CONTROL8: Self = Self(38654705938);
    pub const KEYC_WHEELUP2_CONTROL8: Self = Self(38654706194);
    pub const KEYC_WHEELUP3_CONTROL8: Self = Self(38654706450);
    pub const KEYC_WHEELUP6_CONTROL8: Self = Self(38654707218);
    pub const KEYC_WHEELUP7_CONTROL8: Self = Self(38654707474);
    pub const KEYC_WHEELUP8_CONTROL8: Self = Self(38654707730);
    pub const KEYC_WHEELUP9_CONTROL8: Self = Self(38654707986);
    pub const KEYC_WHEELUP10_CONTROL8: Self = Self(38654708242);
    pub const KEYC_WHEELUP11_CONTROL8: Self = Self(38654708498);
    pub const KEYC_WHEELUP_CONTROL9: Self = Self(38654705683);
    pub const KEYC_WHEELUP1_CONTROL9: Self = Self(38654705939);
    pub const KEYC_WHEELUP2_CONTROL9: Self = Self(38654706195);
    pub const KEYC_WHEELUP3_CONTROL9: Self = Self(38654706451);
    pub const KEYC_WHEELUP6_CONTROL9: Self = Self(38654707219);
    pub const KEYC_WHEELUP7_CONTROL9: Self = Self(38654707475);
    pub const KEYC_WHEELUP8_CONTROL9: Self = Self(38654707731);
    pub const KEYC_WHEELUP9_CONTROL9: Self = Self(38654707987);
    pub const KEYC_WHEELUP10_CONTROL9: Self = Self(38654708243);
    pub const KEYC_WHEELUP11_CONTROL9: Self = Self(38654708499);
    pub const KEYC_MOUSEDOWN_PANE: Self = Self(17179869184);
    pub const KEYC_MOUSEDOWN1_PANE: Self = Self(17179869440);
    pub const KEYC_MOUSEDOWN2_PANE: Self = Self(17179869696);
    pub const KEYC_MOUSEDOWN3_PANE: Self = Self(17179869952);
    pub const KEYC_MOUSEDOWN6_PANE: Self = Self(17179870720);
    pub const KEYC_MOUSEDOWN7_PANE: Self = Self(17179870976);
    pub const KEYC_MOUSEDOWN8_PANE: Self = Self(17179871232);
    pub const KEYC_MOUSEDOWN9_PANE: Self = Self(17179871488);
    pub const KEYC_MOUSEDOWN10_PANE: Self = Self(17179871744);
    pub const KEYC_MOUSEDOWN11_PANE: Self = Self(17179872000);
    pub const KEYC_MOUSEDOWN_STATUS: Self = Self(17179869185);
    pub const KEYC_MOUSEDOWN1_STATUS: Self = Self(17179869441);
    pub const KEYC_MOUSEDOWN2_STATUS: Self = Self(17179869697);
    pub const KEYC_MOUSEDOWN3_STATUS: Self = Self(17179869953);
    pub const KEYC_MOUSEDOWN6_STATUS: Self = Self(17179870721);
    pub const KEYC_MOUSEDOWN7_STATUS: Self = Self(17179870977);
    pub const KEYC_MOUSEDOWN8_STATUS: Self = Self(17179871233);
    pub const KEYC_MOUSEDOWN9_STATUS: Self = Self(17179871489);
    pub const KEYC_MOUSEDOWN10_STATUS: Self = Self(17179871745);
    pub const KEYC_MOUSEDOWN11_STATUS: Self = Self(17179872001);
    pub const KEYC_MOUSEDOWN_STATUS_LEFT: Self = Self(17179869186);
    pub const KEYC_MOUSEDOWN1_STATUS_LEFT: Self = Self(17179869442);
    pub const KEYC_MOUSEDOWN2_STATUS_LEFT: Self = Self(17179869698);
    pub const KEYC_MOUSEDOWN3_STATUS_LEFT: Self = Self(17179869954);
    pub const KEYC_MOUSEDOWN6_STATUS_LEFT: Self = Self(17179870722);
    pub const KEYC_MOUSEDOWN7_STATUS_LEFT: Self = Self(17179870978);
    pub const KEYC_MOUSEDOWN8_STATUS_LEFT: Self = Self(17179871234);
    pub const KEYC_MOUSEDOWN9_STATUS_LEFT: Self = Self(17179871490);
    pub const KEYC_MOUSEDOWN10_STATUS_LEFT: Self = Self(17179871746);
    pub const KEYC_MOUSEDOWN11_STATUS_LEFT: Self = Self(17179872002);
    pub const KEYC_MOUSEDOWN_STATUS_RIGHT: Self = Self(17179869187);
    pub const KEYC_MOUSEDOWN1_STATUS_RIGHT: Self = Self(17179869443);
    pub const KEYC_MOUSEDOWN2_STATUS_RIGHT: Self = Self(17179869699);
    pub const KEYC_MOUSEDOWN3_STATUS_RIGHT: Self = Self(17179869955);
    pub const KEYC_MOUSEDOWN6_STATUS_RIGHT: Self = Self(17179870723);
    pub const KEYC_MOUSEDOWN7_STATUS_RIGHT: Self = Self(17179870979);
    pub const KEYC_MOUSEDOWN8_STATUS_RIGHT: Self = Self(17179871235);
    pub const KEYC_MOUSEDOWN9_STATUS_RIGHT: Self = Self(17179871491);
    pub const KEYC_MOUSEDOWN10_STATUS_RIGHT: Self = Self(17179871747);
    pub const KEYC_MOUSEDOWN11_STATUS_RIGHT: Self = Self(17179872003);
    pub const KEYC_MOUSEDOWN_STATUS_DEFAULT: Self = Self(17179869188);
    pub const KEYC_MOUSEDOWN1_STATUS_DEFAULT: Self = Self(17179869444);
    pub const KEYC_MOUSEDOWN2_STATUS_DEFAULT: Self = Self(17179869700);
    pub const KEYC_MOUSEDOWN3_STATUS_DEFAULT: Self = Self(17179869956);
    pub const KEYC_MOUSEDOWN6_STATUS_DEFAULT: Self = Self(17179870724);
    pub const KEYC_MOUSEDOWN7_STATUS_DEFAULT: Self = Self(17179870980);
    pub const KEYC_MOUSEDOWN8_STATUS_DEFAULT: Self = Self(17179871236);
    pub const KEYC_MOUSEDOWN9_STATUS_DEFAULT: Self = Self(17179871492);
    pub const KEYC_MOUSEDOWN10_STATUS_DEFAULT: Self = Self(17179871748);
    pub const KEYC_MOUSEDOWN11_STATUS_DEFAULT: Self = Self(17179872004);
    pub const KEYC_MOUSEDOWN_BORDER: Self = Self(17179869189);
    pub const KEYC_MOUSEDOWN1_BORDER: Self = Self(17179869445);
    pub const KEYC_MOUSEDOWN2_BORDER: Self = Self(17179869701);
    pub const KEYC_MOUSEDOWN3_BORDER: Self = Self(17179869957);
    pub const KEYC_MOUSEDOWN6_BORDER: Self = Self(17179870725);
    pub const KEYC_MOUSEDOWN7_BORDER: Self = Self(17179870981);
    pub const KEYC_MOUSEDOWN8_BORDER: Self = Self(17179871237);
    pub const KEYC_MOUSEDOWN9_BORDER: Self = Self(17179871493);
    pub const KEYC_MOUSEDOWN10_BORDER: Self = Self(17179871749);
    pub const KEYC_MOUSEDOWN11_BORDER: Self = Self(17179872005);
    pub const KEYC_MOUSEDOWN_SCROLLBAR_UP: Self = Self(17179869190);
    pub const KEYC_MOUSEDOWN1_SCROLLBAR_UP: Self = Self(17179869446);
    pub const KEYC_MOUSEDOWN2_SCROLLBAR_UP: Self = Self(17179869702);
    pub const KEYC_MOUSEDOWN3_SCROLLBAR_UP: Self = Self(17179869958);
    pub const KEYC_MOUSEDOWN6_SCROLLBAR_UP: Self = Self(17179870726);
    pub const KEYC_MOUSEDOWN7_SCROLLBAR_UP: Self = Self(17179870982);
    pub const KEYC_MOUSEDOWN8_SCROLLBAR_UP: Self = Self(17179871238);
    pub const KEYC_MOUSEDOWN9_SCROLLBAR_UP: Self = Self(17179871494);
    pub const KEYC_MOUSEDOWN10_SCROLLBAR_UP: Self = Self(17179871750);
    pub const KEYC_MOUSEDOWN11_SCROLLBAR_UP: Self = Self(17179872006);
    pub const KEYC_MOUSEDOWN_SCROLLBAR_SLIDER: Self = Self(17179869191);
    pub const KEYC_MOUSEDOWN1_SCROLLBAR_SLIDER: Self = Self(17179869447);
    pub const KEYC_MOUSEDOWN2_SCROLLBAR_SLIDER: Self = Self(17179869703);
    pub const KEYC_MOUSEDOWN3_SCROLLBAR_SLIDER: Self = Self(17179869959);
    pub const KEYC_MOUSEDOWN6_SCROLLBAR_SLIDER: Self = Self(17179870727);
    pub const KEYC_MOUSEDOWN7_SCROLLBAR_SLIDER: Self = Self(17179870983);
    pub const KEYC_MOUSEDOWN8_SCROLLBAR_SLIDER: Self = Self(17179871239);
    pub const KEYC_MOUSEDOWN9_SCROLLBAR_SLIDER: Self = Self(17179871495);
    pub const KEYC_MOUSEDOWN10_SCROLLBAR_SLIDER: Self = Self(17179871751);
    pub const KEYC_MOUSEDOWN11_SCROLLBAR_SLIDER: Self = Self(17179872007);
    pub const KEYC_MOUSEDOWN_SCROLLBAR_DOWN: Self = Self(17179869192);
    pub const KEYC_MOUSEDOWN1_SCROLLBAR_DOWN: Self = Self(17179869448);
    pub const KEYC_MOUSEDOWN2_SCROLLBAR_DOWN: Self = Self(17179869704);
    pub const KEYC_MOUSEDOWN3_SCROLLBAR_DOWN: Self = Self(17179869960);
    pub const KEYC_MOUSEDOWN6_SCROLLBAR_DOWN: Self = Self(17179870728);
    pub const KEYC_MOUSEDOWN7_SCROLLBAR_DOWN: Self = Self(17179870984);
    pub const KEYC_MOUSEDOWN8_SCROLLBAR_DOWN: Self = Self(17179871240);
    pub const KEYC_MOUSEDOWN9_SCROLLBAR_DOWN: Self = Self(17179871496);
    pub const KEYC_MOUSEDOWN10_SCROLLBAR_DOWN: Self = Self(17179871752);
    pub const KEYC_MOUSEDOWN11_SCROLLBAR_DOWN: Self = Self(17179872008);
    pub const KEYC_MOUSEDOWN_EMPTY: Self = Self(17179869193);
    pub const KEYC_MOUSEDOWN1_EMPTY: Self = Self(17179869449);
    pub const KEYC_MOUSEDOWN2_EMPTY: Self = Self(17179869705);
    pub const KEYC_MOUSEDOWN3_EMPTY: Self = Self(17179869961);
    pub const KEYC_MOUSEDOWN6_EMPTY: Self = Self(17179870729);
    pub const KEYC_MOUSEDOWN7_EMPTY: Self = Self(17179870985);
    pub const KEYC_MOUSEDOWN8_EMPTY: Self = Self(17179871241);
    pub const KEYC_MOUSEDOWN9_EMPTY: Self = Self(17179871497);
    pub const KEYC_MOUSEDOWN10_EMPTY: Self = Self(17179871753);
    pub const KEYC_MOUSEDOWN11_EMPTY: Self = Self(17179872009);
    pub const KEYC_MOUSEDOWN_CONTROL0: Self = Self(17179869194);
    pub const KEYC_MOUSEDOWN1_CONTROL0: Self = Self(17179869450);
    pub const KEYC_MOUSEDOWN2_CONTROL0: Self = Self(17179869706);
    pub const KEYC_MOUSEDOWN3_CONTROL0: Self = Self(17179869962);
    pub const KEYC_MOUSEDOWN6_CONTROL0: Self = Self(17179870730);
    pub const KEYC_MOUSEDOWN7_CONTROL0: Self = Self(17179870986);
    pub const KEYC_MOUSEDOWN8_CONTROL0: Self = Self(17179871242);
    pub const KEYC_MOUSEDOWN9_CONTROL0: Self = Self(17179871498);
    pub const KEYC_MOUSEDOWN10_CONTROL0: Self = Self(17179871754);
    pub const KEYC_MOUSEDOWN11_CONTROL0: Self = Self(17179872010);
    pub const KEYC_MOUSEDOWN_CONTROL1: Self = Self(17179869195);
    pub const KEYC_MOUSEDOWN1_CONTROL1: Self = Self(17179869451);
    pub const KEYC_MOUSEDOWN2_CONTROL1: Self = Self(17179869707);
    pub const KEYC_MOUSEDOWN3_CONTROL1: Self = Self(17179869963);
    pub const KEYC_MOUSEDOWN6_CONTROL1: Self = Self(17179870731);
    pub const KEYC_MOUSEDOWN7_CONTROL1: Self = Self(17179870987);
    pub const KEYC_MOUSEDOWN8_CONTROL1: Self = Self(17179871243);
    pub const KEYC_MOUSEDOWN9_CONTROL1: Self = Self(17179871499);
    pub const KEYC_MOUSEDOWN10_CONTROL1: Self = Self(17179871755);
    pub const KEYC_MOUSEDOWN11_CONTROL1: Self = Self(17179872011);
    pub const KEYC_MOUSEDOWN_CONTROL2: Self = Self(17179869196);
    pub const KEYC_MOUSEDOWN1_CONTROL2: Self = Self(17179869452);
    pub const KEYC_MOUSEDOWN2_CONTROL2: Self = Self(17179869708);
    pub const KEYC_MOUSEDOWN3_CONTROL2: Self = Self(17179869964);
    pub const KEYC_MOUSEDOWN6_CONTROL2: Self = Self(17179870732);
    pub const KEYC_MOUSEDOWN7_CONTROL2: Self = Self(17179870988);
    pub const KEYC_MOUSEDOWN8_CONTROL2: Self = Self(17179871244);
    pub const KEYC_MOUSEDOWN9_CONTROL2: Self = Self(17179871500);
    pub const KEYC_MOUSEDOWN10_CONTROL2: Self = Self(17179871756);
    pub const KEYC_MOUSEDOWN11_CONTROL2: Self = Self(17179872012);
    pub const KEYC_MOUSEDOWN_CONTROL3: Self = Self(17179869197);
    pub const KEYC_MOUSEDOWN1_CONTROL3: Self = Self(17179869453);
    pub const KEYC_MOUSEDOWN2_CONTROL3: Self = Self(17179869709);
    pub const KEYC_MOUSEDOWN3_CONTROL3: Self = Self(17179869965);
    pub const KEYC_MOUSEDOWN6_CONTROL3: Self = Self(17179870733);
    pub const KEYC_MOUSEDOWN7_CONTROL3: Self = Self(17179870989);
    pub const KEYC_MOUSEDOWN8_CONTROL3: Self = Self(17179871245);
    pub const KEYC_MOUSEDOWN9_CONTROL3: Self = Self(17179871501);
    pub const KEYC_MOUSEDOWN10_CONTROL3: Self = Self(17179871757);
    pub const KEYC_MOUSEDOWN11_CONTROL3: Self = Self(17179872013);
    pub const KEYC_MOUSEDOWN_CONTROL4: Self = Self(17179869198);
    pub const KEYC_MOUSEDOWN1_CONTROL4: Self = Self(17179869454);
    pub const KEYC_MOUSEDOWN2_CONTROL4: Self = Self(17179869710);
    pub const KEYC_MOUSEDOWN3_CONTROL4: Self = Self(17179869966);
    pub const KEYC_MOUSEDOWN6_CONTROL4: Self = Self(17179870734);
    pub const KEYC_MOUSEDOWN7_CONTROL4: Self = Self(17179870990);
    pub const KEYC_MOUSEDOWN8_CONTROL4: Self = Self(17179871246);
    pub const KEYC_MOUSEDOWN9_CONTROL4: Self = Self(17179871502);
    pub const KEYC_MOUSEDOWN10_CONTROL4: Self = Self(17179871758);
    pub const KEYC_MOUSEDOWN11_CONTROL4: Self = Self(17179872014);
    pub const KEYC_MOUSEDOWN_CONTROL5: Self = Self(17179869199);
    pub const KEYC_MOUSEDOWN1_CONTROL5: Self = Self(17179869455);
    pub const KEYC_MOUSEDOWN2_CONTROL5: Self = Self(17179869711);
    pub const KEYC_MOUSEDOWN3_CONTROL5: Self = Self(17179869967);
    pub const KEYC_MOUSEDOWN6_CONTROL5: Self = Self(17179870735);
    pub const KEYC_MOUSEDOWN7_CONTROL5: Self = Self(17179870991);
    pub const KEYC_MOUSEDOWN8_CONTROL5: Self = Self(17179871247);
    pub const KEYC_MOUSEDOWN9_CONTROL5: Self = Self(17179871503);
    pub const KEYC_MOUSEDOWN10_CONTROL5: Self = Self(17179871759);
    pub const KEYC_MOUSEDOWN11_CONTROL5: Self = Self(17179872015);
    pub const KEYC_MOUSEDOWN_CONTROL6: Self = Self(17179869200);
    pub const KEYC_MOUSEDOWN1_CONTROL6: Self = Self(17179869456);
    pub const KEYC_MOUSEDOWN2_CONTROL6: Self = Self(17179869712);
    pub const KEYC_MOUSEDOWN3_CONTROL6: Self = Self(17179869968);
    pub const KEYC_MOUSEDOWN6_CONTROL6: Self = Self(17179870736);
    pub const KEYC_MOUSEDOWN7_CONTROL6: Self = Self(17179870992);
    pub const KEYC_MOUSEDOWN8_CONTROL6: Self = Self(17179871248);
    pub const KEYC_MOUSEDOWN9_CONTROL6: Self = Self(17179871504);
    pub const KEYC_MOUSEDOWN10_CONTROL6: Self = Self(17179871760);
    pub const KEYC_MOUSEDOWN11_CONTROL6: Self = Self(17179872016);
    pub const KEYC_MOUSEDOWN_CONTROL7: Self = Self(17179869201);
    pub const KEYC_MOUSEDOWN1_CONTROL7: Self = Self(17179869457);
    pub const KEYC_MOUSEDOWN2_CONTROL7: Self = Self(17179869713);
    pub const KEYC_MOUSEDOWN3_CONTROL7: Self = Self(17179869969);
    pub const KEYC_MOUSEDOWN6_CONTROL7: Self = Self(17179870737);
    pub const KEYC_MOUSEDOWN7_CONTROL7: Self = Self(17179870993);
    pub const KEYC_MOUSEDOWN8_CONTROL7: Self = Self(17179871249);
    pub const KEYC_MOUSEDOWN9_CONTROL7: Self = Self(17179871505);
    pub const KEYC_MOUSEDOWN10_CONTROL7: Self = Self(17179871761);
    pub const KEYC_MOUSEDOWN11_CONTROL7: Self = Self(17179872017);
    pub const KEYC_MOUSEDOWN_CONTROL8: Self = Self(17179869202);
    pub const KEYC_MOUSEDOWN1_CONTROL8: Self = Self(17179869458);
    pub const KEYC_MOUSEDOWN2_CONTROL8: Self = Self(17179869714);
    pub const KEYC_MOUSEDOWN3_CONTROL8: Self = Self(17179869970);
    pub const KEYC_MOUSEDOWN6_CONTROL8: Self = Self(17179870738);
    pub const KEYC_MOUSEDOWN7_CONTROL8: Self = Self(17179870994);
    pub const KEYC_MOUSEDOWN8_CONTROL8: Self = Self(17179871250);
    pub const KEYC_MOUSEDOWN9_CONTROL8: Self = Self(17179871506);
    pub const KEYC_MOUSEDOWN10_CONTROL8: Self = Self(17179871762);
    pub const KEYC_MOUSEDOWN11_CONTROL8: Self = Self(17179872018);
    pub const KEYC_MOUSEDOWN_CONTROL9: Self = Self(17179869203);
    pub const KEYC_MOUSEDOWN1_CONTROL9: Self = Self(17179869459);
    pub const KEYC_MOUSEDOWN2_CONTROL9: Self = Self(17179869715);
    pub const KEYC_MOUSEDOWN3_CONTROL9: Self = Self(17179869971);
    pub const KEYC_MOUSEDOWN6_CONTROL9: Self = Self(17179870739);
    pub const KEYC_MOUSEDOWN7_CONTROL9: Self = Self(17179870995);
    pub const KEYC_MOUSEDOWN8_CONTROL9: Self = Self(17179871251);
    pub const KEYC_MOUSEDOWN9_CONTROL9: Self = Self(17179871507);
    pub const KEYC_MOUSEDOWN10_CONTROL9: Self = Self(17179871763);
    pub const KEYC_MOUSEDOWN11_CONTROL9: Self = Self(17179872019);
    pub const KEYC_MOUSEUP_PANE: Self = Self(21474836480);
    pub const KEYC_MOUSEUP1_PANE: Self = Self(21474836736);
    pub const KEYC_MOUSEUP2_PANE: Self = Self(21474836992);
    pub const KEYC_MOUSEUP3_PANE: Self = Self(21474837248);
    pub const KEYC_MOUSEUP6_PANE: Self = Self(21474838016);
    pub const KEYC_MOUSEUP7_PANE: Self = Self(21474838272);
    pub const KEYC_MOUSEUP8_PANE: Self = Self(21474838528);
    pub const KEYC_MOUSEUP9_PANE: Self = Self(21474838784);
    pub const KEYC_MOUSEUP10_PANE: Self = Self(21474839040);
    pub const KEYC_MOUSEUP11_PANE: Self = Self(21474839296);
    pub const KEYC_MOUSEUP_STATUS: Self = Self(21474836481);
    pub const KEYC_MOUSEUP1_STATUS: Self = Self(21474836737);
    pub const KEYC_MOUSEUP2_STATUS: Self = Self(21474836993);
    pub const KEYC_MOUSEUP3_STATUS: Self = Self(21474837249);
    pub const KEYC_MOUSEUP6_STATUS: Self = Self(21474838017);
    pub const KEYC_MOUSEUP7_STATUS: Self = Self(21474838273);
    pub const KEYC_MOUSEUP8_STATUS: Self = Self(21474838529);
    pub const KEYC_MOUSEUP9_STATUS: Self = Self(21474838785);
    pub const KEYC_MOUSEUP10_STATUS: Self = Self(21474839041);
    pub const KEYC_MOUSEUP11_STATUS: Self = Self(21474839297);
    pub const KEYC_MOUSEUP_STATUS_LEFT: Self = Self(21474836482);
    pub const KEYC_MOUSEUP1_STATUS_LEFT: Self = Self(21474836738);
    pub const KEYC_MOUSEUP2_STATUS_LEFT: Self = Self(21474836994);
    pub const KEYC_MOUSEUP3_STATUS_LEFT: Self = Self(21474837250);
    pub const KEYC_MOUSEUP6_STATUS_LEFT: Self = Self(21474838018);
    pub const KEYC_MOUSEUP7_STATUS_LEFT: Self = Self(21474838274);
    pub const KEYC_MOUSEUP8_STATUS_LEFT: Self = Self(21474838530);
    pub const KEYC_MOUSEUP9_STATUS_LEFT: Self = Self(21474838786);
    pub const KEYC_MOUSEUP10_STATUS_LEFT: Self = Self(21474839042);
    pub const KEYC_MOUSEUP11_STATUS_LEFT: Self = Self(21474839298);
    pub const KEYC_MOUSEUP_STATUS_RIGHT: Self = Self(21474836483);
    pub const KEYC_MOUSEUP1_STATUS_RIGHT: Self = Self(21474836739);
    pub const KEYC_MOUSEUP2_STATUS_RIGHT: Self = Self(21474836995);
    pub const KEYC_MOUSEUP3_STATUS_RIGHT: Self = Self(21474837251);
    pub const KEYC_MOUSEUP6_STATUS_RIGHT: Self = Self(21474838019);
    pub const KEYC_MOUSEUP7_STATUS_RIGHT: Self = Self(21474838275);
    pub const KEYC_MOUSEUP8_STATUS_RIGHT: Self = Self(21474838531);
    pub const KEYC_MOUSEUP9_STATUS_RIGHT: Self = Self(21474838787);
    pub const KEYC_MOUSEUP10_STATUS_RIGHT: Self = Self(21474839043);
    pub const KEYC_MOUSEUP11_STATUS_RIGHT: Self = Self(21474839299);
    pub const KEYC_MOUSEUP_STATUS_DEFAULT: Self = Self(21474836484);
    pub const KEYC_MOUSEUP1_STATUS_DEFAULT: Self = Self(21474836740);
    pub const KEYC_MOUSEUP2_STATUS_DEFAULT: Self = Self(21474836996);
    pub const KEYC_MOUSEUP3_STATUS_DEFAULT: Self = Self(21474837252);
    pub const KEYC_MOUSEUP6_STATUS_DEFAULT: Self = Self(21474838020);
    pub const KEYC_MOUSEUP7_STATUS_DEFAULT: Self = Self(21474838276);
    pub const KEYC_MOUSEUP8_STATUS_DEFAULT: Self = Self(21474838532);
    pub const KEYC_MOUSEUP9_STATUS_DEFAULT: Self = Self(21474838788);
    pub const KEYC_MOUSEUP10_STATUS_DEFAULT: Self = Self(21474839044);
    pub const KEYC_MOUSEUP11_STATUS_DEFAULT: Self = Self(21474839300);
    pub const KEYC_MOUSEUP_BORDER: Self = Self(21474836485);
    pub const KEYC_MOUSEUP1_BORDER: Self = Self(21474836741);
    pub const KEYC_MOUSEUP2_BORDER: Self = Self(21474836997);
    pub const KEYC_MOUSEUP3_BORDER: Self = Self(21474837253);
    pub const KEYC_MOUSEUP6_BORDER: Self = Self(21474838021);
    pub const KEYC_MOUSEUP7_BORDER: Self = Self(21474838277);
    pub const KEYC_MOUSEUP8_BORDER: Self = Self(21474838533);
    pub const KEYC_MOUSEUP9_BORDER: Self = Self(21474838789);
    pub const KEYC_MOUSEUP10_BORDER: Self = Self(21474839045);
    pub const KEYC_MOUSEUP11_BORDER: Self = Self(21474839301);
    pub const KEYC_MOUSEUP_SCROLLBAR_UP: Self = Self(21474836486);
    pub const KEYC_MOUSEUP1_SCROLLBAR_UP: Self = Self(21474836742);
    pub const KEYC_MOUSEUP2_SCROLLBAR_UP: Self = Self(21474836998);
    pub const KEYC_MOUSEUP3_SCROLLBAR_UP: Self = Self(21474837254);
    pub const KEYC_MOUSEUP6_SCROLLBAR_UP: Self = Self(21474838022);
    pub const KEYC_MOUSEUP7_SCROLLBAR_UP: Self = Self(21474838278);
    pub const KEYC_MOUSEUP8_SCROLLBAR_UP: Self = Self(21474838534);
    pub const KEYC_MOUSEUP9_SCROLLBAR_UP: Self = Self(21474838790);
    pub const KEYC_MOUSEUP10_SCROLLBAR_UP: Self = Self(21474839046);
    pub const KEYC_MOUSEUP11_SCROLLBAR_UP: Self = Self(21474839302);
    pub const KEYC_MOUSEUP_SCROLLBAR_SLIDER: Self = Self(21474836487);
    pub const KEYC_MOUSEUP1_SCROLLBAR_SLIDER: Self = Self(21474836743);
    pub const KEYC_MOUSEUP2_SCROLLBAR_SLIDER: Self = Self(21474836999);
    pub const KEYC_MOUSEUP3_SCROLLBAR_SLIDER: Self = Self(21474837255);
    pub const KEYC_MOUSEUP6_SCROLLBAR_SLIDER: Self = Self(21474838023);
    pub const KEYC_MOUSEUP7_SCROLLBAR_SLIDER: Self = Self(21474838279);
    pub const KEYC_MOUSEUP8_SCROLLBAR_SLIDER: Self = Self(21474838535);
    pub const KEYC_MOUSEUP9_SCROLLBAR_SLIDER: Self = Self(21474838791);
    pub const KEYC_MOUSEUP10_SCROLLBAR_SLIDER: Self = Self(21474839047);
    pub const KEYC_MOUSEUP11_SCROLLBAR_SLIDER: Self = Self(21474839303);
    pub const KEYC_MOUSEUP_SCROLLBAR_DOWN: Self = Self(21474836488);
    pub const KEYC_MOUSEUP1_SCROLLBAR_DOWN: Self = Self(21474836744);
    pub const KEYC_MOUSEUP2_SCROLLBAR_DOWN: Self = Self(21474837000);
    pub const KEYC_MOUSEUP3_SCROLLBAR_DOWN: Self = Self(21474837256);
    pub const KEYC_MOUSEUP6_SCROLLBAR_DOWN: Self = Self(21474838024);
    pub const KEYC_MOUSEUP7_SCROLLBAR_DOWN: Self = Self(21474838280);
    pub const KEYC_MOUSEUP8_SCROLLBAR_DOWN: Self = Self(21474838536);
    pub const KEYC_MOUSEUP9_SCROLLBAR_DOWN: Self = Self(21474838792);
    pub const KEYC_MOUSEUP10_SCROLLBAR_DOWN: Self = Self(21474839048);
    pub const KEYC_MOUSEUP11_SCROLLBAR_DOWN: Self = Self(21474839304);
    pub const KEYC_MOUSEUP_EMPTY: Self = Self(21474836489);
    pub const KEYC_MOUSEUP1_EMPTY: Self = Self(21474836745);
    pub const KEYC_MOUSEUP2_EMPTY: Self = Self(21474837001);
    pub const KEYC_MOUSEUP3_EMPTY: Self = Self(21474837257);
    pub const KEYC_MOUSEUP6_EMPTY: Self = Self(21474838025);
    pub const KEYC_MOUSEUP7_EMPTY: Self = Self(21474838281);
    pub const KEYC_MOUSEUP8_EMPTY: Self = Self(21474838537);
    pub const KEYC_MOUSEUP9_EMPTY: Self = Self(21474838793);
    pub const KEYC_MOUSEUP10_EMPTY: Self = Self(21474839049);
    pub const KEYC_MOUSEUP11_EMPTY: Self = Self(21474839305);
    pub const KEYC_MOUSEUP_CONTROL0: Self = Self(21474836490);
    pub const KEYC_MOUSEUP1_CONTROL0: Self = Self(21474836746);
    pub const KEYC_MOUSEUP2_CONTROL0: Self = Self(21474837002);
    pub const KEYC_MOUSEUP3_CONTROL0: Self = Self(21474837258);
    pub const KEYC_MOUSEUP6_CONTROL0: Self = Self(21474838026);
    pub const KEYC_MOUSEUP7_CONTROL0: Self = Self(21474838282);
    pub const KEYC_MOUSEUP8_CONTROL0: Self = Self(21474838538);
    pub const KEYC_MOUSEUP9_CONTROL0: Self = Self(21474838794);
    pub const KEYC_MOUSEUP10_CONTROL0: Self = Self(21474839050);
    pub const KEYC_MOUSEUP11_CONTROL0: Self = Self(21474839306);
    pub const KEYC_MOUSEUP_CONTROL1: Self = Self(21474836491);
    pub const KEYC_MOUSEUP1_CONTROL1: Self = Self(21474836747);
    pub const KEYC_MOUSEUP2_CONTROL1: Self = Self(21474837003);
    pub const KEYC_MOUSEUP3_CONTROL1: Self = Self(21474837259);
    pub const KEYC_MOUSEUP6_CONTROL1: Self = Self(21474838027);
    pub const KEYC_MOUSEUP7_CONTROL1: Self = Self(21474838283);
    pub const KEYC_MOUSEUP8_CONTROL1: Self = Self(21474838539);
    pub const KEYC_MOUSEUP9_CONTROL1: Self = Self(21474838795);
    pub const KEYC_MOUSEUP10_CONTROL1: Self = Self(21474839051);
    pub const KEYC_MOUSEUP11_CONTROL1: Self = Self(21474839307);
    pub const KEYC_MOUSEUP_CONTROL2: Self = Self(21474836492);
    pub const KEYC_MOUSEUP1_CONTROL2: Self = Self(21474836748);
    pub const KEYC_MOUSEUP2_CONTROL2: Self = Self(21474837004);
    pub const KEYC_MOUSEUP3_CONTROL2: Self = Self(21474837260);
    pub const KEYC_MOUSEUP6_CONTROL2: Self = Self(21474838028);
    pub const KEYC_MOUSEUP7_CONTROL2: Self = Self(21474838284);
    pub const KEYC_MOUSEUP8_CONTROL2: Self = Self(21474838540);
    pub const KEYC_MOUSEUP9_CONTROL2: Self = Self(21474838796);
    pub const KEYC_MOUSEUP10_CONTROL2: Self = Self(21474839052);
    pub const KEYC_MOUSEUP11_CONTROL2: Self = Self(21474839308);
    pub const KEYC_MOUSEUP_CONTROL3: Self = Self(21474836493);
    pub const KEYC_MOUSEUP1_CONTROL3: Self = Self(21474836749);
    pub const KEYC_MOUSEUP2_CONTROL3: Self = Self(21474837005);
    pub const KEYC_MOUSEUP3_CONTROL3: Self = Self(21474837261);
    pub const KEYC_MOUSEUP6_CONTROL3: Self = Self(21474838029);
    pub const KEYC_MOUSEUP7_CONTROL3: Self = Self(21474838285);
    pub const KEYC_MOUSEUP8_CONTROL3: Self = Self(21474838541);
    pub const KEYC_MOUSEUP9_CONTROL3: Self = Self(21474838797);
    pub const KEYC_MOUSEUP10_CONTROL3: Self = Self(21474839053);
    pub const KEYC_MOUSEUP11_CONTROL3: Self = Self(21474839309);
    pub const KEYC_MOUSEUP_CONTROL4: Self = Self(21474836494);
    pub const KEYC_MOUSEUP1_CONTROL4: Self = Self(21474836750);
    pub const KEYC_MOUSEUP2_CONTROL4: Self = Self(21474837006);
    pub const KEYC_MOUSEUP3_CONTROL4: Self = Self(21474837262);
    pub const KEYC_MOUSEUP6_CONTROL4: Self = Self(21474838030);
    pub const KEYC_MOUSEUP7_CONTROL4: Self = Self(21474838286);
    pub const KEYC_MOUSEUP8_CONTROL4: Self = Self(21474838542);
    pub const KEYC_MOUSEUP9_CONTROL4: Self = Self(21474838798);
    pub const KEYC_MOUSEUP10_CONTROL4: Self = Self(21474839054);
    pub const KEYC_MOUSEUP11_CONTROL4: Self = Self(21474839310);
    pub const KEYC_MOUSEUP_CONTROL5: Self = Self(21474836495);
    pub const KEYC_MOUSEUP1_CONTROL5: Self = Self(21474836751);
    pub const KEYC_MOUSEUP2_CONTROL5: Self = Self(21474837007);
    pub const KEYC_MOUSEUP3_CONTROL5: Self = Self(21474837263);
    pub const KEYC_MOUSEUP6_CONTROL5: Self = Self(21474838031);
    pub const KEYC_MOUSEUP7_CONTROL5: Self = Self(21474838287);
    pub const KEYC_MOUSEUP8_CONTROL5: Self = Self(21474838543);
    pub const KEYC_MOUSEUP9_CONTROL5: Self = Self(21474838799);
    pub const KEYC_MOUSEUP10_CONTROL5: Self = Self(21474839055);
    pub const KEYC_MOUSEUP11_CONTROL5: Self = Self(21474839311);
    pub const KEYC_MOUSEUP_CONTROL6: Self = Self(21474836496);
    pub const KEYC_MOUSEUP1_CONTROL6: Self = Self(21474836752);
    pub const KEYC_MOUSEUP2_CONTROL6: Self = Self(21474837008);
    pub const KEYC_MOUSEUP3_CONTROL6: Self = Self(21474837264);
    pub const KEYC_MOUSEUP6_CONTROL6: Self = Self(21474838032);
    pub const KEYC_MOUSEUP7_CONTROL6: Self = Self(21474838288);
    pub const KEYC_MOUSEUP8_CONTROL6: Self = Self(21474838544);
    pub const KEYC_MOUSEUP9_CONTROL6: Self = Self(21474838800);
    pub const KEYC_MOUSEUP10_CONTROL6: Self = Self(21474839056);
    pub const KEYC_MOUSEUP11_CONTROL6: Self = Self(21474839312);
    pub const KEYC_MOUSEUP_CONTROL7: Self = Self(21474836497);
    pub const KEYC_MOUSEUP1_CONTROL7: Self = Self(21474836753);
    pub const KEYC_MOUSEUP2_CONTROL7: Self = Self(21474837009);
    pub const KEYC_MOUSEUP3_CONTROL7: Self = Self(21474837265);
    pub const KEYC_MOUSEUP6_CONTROL7: Self = Self(21474838033);
    pub const KEYC_MOUSEUP7_CONTROL7: Self = Self(21474838289);
    pub const KEYC_MOUSEUP8_CONTROL7: Self = Self(21474838545);
    pub const KEYC_MOUSEUP9_CONTROL7: Self = Self(21474838801);
    pub const KEYC_MOUSEUP10_CONTROL7: Self = Self(21474839057);
    pub const KEYC_MOUSEUP11_CONTROL7: Self = Self(21474839313);
    pub const KEYC_MOUSEUP_CONTROL8: Self = Self(21474836498);
    pub const KEYC_MOUSEUP1_CONTROL8: Self = Self(21474836754);
    pub const KEYC_MOUSEUP2_CONTROL8: Self = Self(21474837010);
    pub const KEYC_MOUSEUP3_CONTROL8: Self = Self(21474837266);
    pub const KEYC_MOUSEUP6_CONTROL8: Self = Self(21474838034);
    pub const KEYC_MOUSEUP7_CONTROL8: Self = Self(21474838290);
    pub const KEYC_MOUSEUP8_CONTROL8: Self = Self(21474838546);
    pub const KEYC_MOUSEUP9_CONTROL8: Self = Self(21474838802);
    pub const KEYC_MOUSEUP10_CONTROL8: Self = Self(21474839058);
    pub const KEYC_MOUSEUP11_CONTROL8: Self = Self(21474839314);
    pub const KEYC_MOUSEUP_CONTROL9: Self = Self(21474836499);
    pub const KEYC_MOUSEUP1_CONTROL9: Self = Self(21474836755);
    pub const KEYC_MOUSEUP2_CONTROL9: Self = Self(21474837011);
    pub const KEYC_MOUSEUP3_CONTROL9: Self = Self(21474837267);
    pub const KEYC_MOUSEUP6_CONTROL9: Self = Self(21474838035);
    pub const KEYC_MOUSEUP7_CONTROL9: Self = Self(21474838291);
    pub const KEYC_MOUSEUP8_CONTROL9: Self = Self(21474838547);
    pub const KEYC_MOUSEUP9_CONTROL9: Self = Self(21474838803);
    pub const KEYC_MOUSEUP10_CONTROL9: Self = Self(21474839059);
    pub const KEYC_MOUSEUP11_CONTROL9: Self = Self(21474839315);
    pub const KEYC_MOUSEDRAG_PANE: Self = Self(25769803776);
    pub const KEYC_MOUSEDRAG1_PANE: Self = Self(25769804032);
    pub const KEYC_MOUSEDRAG2_PANE: Self = Self(25769804288);
    pub const KEYC_MOUSEDRAG3_PANE: Self = Self(25769804544);
    pub const KEYC_MOUSEDRAG6_PANE: Self = Self(25769805312);
    pub const KEYC_MOUSEDRAG7_PANE: Self = Self(25769805568);
    pub const KEYC_MOUSEDRAG8_PANE: Self = Self(25769805824);
    pub const KEYC_MOUSEDRAG9_PANE: Self = Self(25769806080);
    pub const KEYC_MOUSEDRAG10_PANE: Self = Self(25769806336);
    pub const KEYC_MOUSEDRAG11_PANE: Self = Self(25769806592);
    pub const KEYC_MOUSEDRAG_STATUS: Self = Self(25769803777);
    pub const KEYC_MOUSEDRAG1_STATUS: Self = Self(25769804033);
    pub const KEYC_MOUSEDRAG2_STATUS: Self = Self(25769804289);
    pub const KEYC_MOUSEDRAG3_STATUS: Self = Self(25769804545);
    pub const KEYC_MOUSEDRAG6_STATUS: Self = Self(25769805313);
    pub const KEYC_MOUSEDRAG7_STATUS: Self = Self(25769805569);
    pub const KEYC_MOUSEDRAG8_STATUS: Self = Self(25769805825);
    pub const KEYC_MOUSEDRAG9_STATUS: Self = Self(25769806081);
    pub const KEYC_MOUSEDRAG10_STATUS: Self = Self(25769806337);
    pub const KEYC_MOUSEDRAG11_STATUS: Self = Self(25769806593);
    pub const KEYC_MOUSEDRAG_STATUS_LEFT: Self = Self(25769803778);
    pub const KEYC_MOUSEDRAG1_STATUS_LEFT: Self = Self(25769804034);
    pub const KEYC_MOUSEDRAG2_STATUS_LEFT: Self = Self(25769804290);
    pub const KEYC_MOUSEDRAG3_STATUS_LEFT: Self = Self(25769804546);
    pub const KEYC_MOUSEDRAG6_STATUS_LEFT: Self = Self(25769805314);
    pub const KEYC_MOUSEDRAG7_STATUS_LEFT: Self = Self(25769805570);
    pub const KEYC_MOUSEDRAG8_STATUS_LEFT: Self = Self(25769805826);
    pub const KEYC_MOUSEDRAG9_STATUS_LEFT: Self = Self(25769806082);
    pub const KEYC_MOUSEDRAG10_STATUS_LEFT: Self = Self(25769806338);
    pub const KEYC_MOUSEDRAG11_STATUS_LEFT: Self = Self(25769806594);
    pub const KEYC_MOUSEDRAG_STATUS_RIGHT: Self = Self(25769803779);
    pub const KEYC_MOUSEDRAG1_STATUS_RIGHT: Self = Self(25769804035);
    pub const KEYC_MOUSEDRAG2_STATUS_RIGHT: Self = Self(25769804291);
    pub const KEYC_MOUSEDRAG3_STATUS_RIGHT: Self = Self(25769804547);
    pub const KEYC_MOUSEDRAG6_STATUS_RIGHT: Self = Self(25769805315);
    pub const KEYC_MOUSEDRAG7_STATUS_RIGHT: Self = Self(25769805571);
    pub const KEYC_MOUSEDRAG8_STATUS_RIGHT: Self = Self(25769805827);
    pub const KEYC_MOUSEDRAG9_STATUS_RIGHT: Self = Self(25769806083);
    pub const KEYC_MOUSEDRAG10_STATUS_RIGHT: Self = Self(25769806339);
    pub const KEYC_MOUSEDRAG11_STATUS_RIGHT: Self = Self(25769806595);
    pub const KEYC_MOUSEDRAG_STATUS_DEFAULT: Self = Self(25769803780);
    pub const KEYC_MOUSEDRAG1_STATUS_DEFAULT: Self = Self(25769804036);
    pub const KEYC_MOUSEDRAG2_STATUS_DEFAULT: Self = Self(25769804292);
    pub const KEYC_MOUSEDRAG3_STATUS_DEFAULT: Self = Self(25769804548);
    pub const KEYC_MOUSEDRAG6_STATUS_DEFAULT: Self = Self(25769805316);
    pub const KEYC_MOUSEDRAG7_STATUS_DEFAULT: Self = Self(25769805572);
    pub const KEYC_MOUSEDRAG8_STATUS_DEFAULT: Self = Self(25769805828);
    pub const KEYC_MOUSEDRAG9_STATUS_DEFAULT: Self = Self(25769806084);
    pub const KEYC_MOUSEDRAG10_STATUS_DEFAULT: Self = Self(25769806340);
    pub const KEYC_MOUSEDRAG11_STATUS_DEFAULT: Self = Self(25769806596);
    pub const KEYC_MOUSEDRAG_BORDER: Self = Self(25769803781);
    pub const KEYC_MOUSEDRAG1_BORDER: Self = Self(25769804037);
    pub const KEYC_MOUSEDRAG2_BORDER: Self = Self(25769804293);
    pub const KEYC_MOUSEDRAG3_BORDER: Self = Self(25769804549);
    pub const KEYC_MOUSEDRAG6_BORDER: Self = Self(25769805317);
    pub const KEYC_MOUSEDRAG7_BORDER: Self = Self(25769805573);
    pub const KEYC_MOUSEDRAG8_BORDER: Self = Self(25769805829);
    pub const KEYC_MOUSEDRAG9_BORDER: Self = Self(25769806085);
    pub const KEYC_MOUSEDRAG10_BORDER: Self = Self(25769806341);
    pub const KEYC_MOUSEDRAG11_BORDER: Self = Self(25769806597);
    pub const KEYC_MOUSEDRAG_SCROLLBAR_UP: Self = Self(25769803782);
    pub const KEYC_MOUSEDRAG1_SCROLLBAR_UP: Self = Self(25769804038);
    pub const KEYC_MOUSEDRAG2_SCROLLBAR_UP: Self = Self(25769804294);
    pub const KEYC_MOUSEDRAG3_SCROLLBAR_UP: Self = Self(25769804550);
    pub const KEYC_MOUSEDRAG6_SCROLLBAR_UP: Self = Self(25769805318);
    pub const KEYC_MOUSEDRAG7_SCROLLBAR_UP: Self = Self(25769805574);
    pub const KEYC_MOUSEDRAG8_SCROLLBAR_UP: Self = Self(25769805830);
    pub const KEYC_MOUSEDRAG9_SCROLLBAR_UP: Self = Self(25769806086);
    pub const KEYC_MOUSEDRAG10_SCROLLBAR_UP: Self = Self(25769806342);
    pub const KEYC_MOUSEDRAG11_SCROLLBAR_UP: Self = Self(25769806598);
    pub const KEYC_MOUSEDRAG_SCROLLBAR_SLIDER: Self = Self(25769803783);
    pub const KEYC_MOUSEDRAG1_SCROLLBAR_SLIDER: Self = Self(25769804039);
    pub const KEYC_MOUSEDRAG2_SCROLLBAR_SLIDER: Self = Self(25769804295);
    pub const KEYC_MOUSEDRAG3_SCROLLBAR_SLIDER: Self = Self(25769804551);
    pub const KEYC_MOUSEDRAG6_SCROLLBAR_SLIDER: Self = Self(25769805319);
    pub const KEYC_MOUSEDRAG7_SCROLLBAR_SLIDER: Self = Self(25769805575);
    pub const KEYC_MOUSEDRAG8_SCROLLBAR_SLIDER: Self = Self(25769805831);
    pub const KEYC_MOUSEDRAG9_SCROLLBAR_SLIDER: Self = Self(25769806087);
    pub const KEYC_MOUSEDRAG10_SCROLLBAR_SLIDER: Self = Self(25769806343);
    pub const KEYC_MOUSEDRAG11_SCROLLBAR_SLIDER: Self = Self(25769806599);
    pub const KEYC_MOUSEDRAG_SCROLLBAR_DOWN: Self = Self(25769803784);
    pub const KEYC_MOUSEDRAG1_SCROLLBAR_DOWN: Self = Self(25769804040);
    pub const KEYC_MOUSEDRAG2_SCROLLBAR_DOWN: Self = Self(25769804296);
    pub const KEYC_MOUSEDRAG3_SCROLLBAR_DOWN: Self = Self(25769804552);
    pub const KEYC_MOUSEDRAG6_SCROLLBAR_DOWN: Self = Self(25769805320);
    pub const KEYC_MOUSEDRAG7_SCROLLBAR_DOWN: Self = Self(25769805576);
    pub const KEYC_MOUSEDRAG8_SCROLLBAR_DOWN: Self = Self(25769805832);
    pub const KEYC_MOUSEDRAG9_SCROLLBAR_DOWN: Self = Self(25769806088);
    pub const KEYC_MOUSEDRAG10_SCROLLBAR_DOWN: Self = Self(25769806344);
    pub const KEYC_MOUSEDRAG11_SCROLLBAR_DOWN: Self = Self(25769806600);
    pub const KEYC_MOUSEDRAG_EMPTY: Self = Self(25769803785);
    pub const KEYC_MOUSEDRAG1_EMPTY: Self = Self(25769804041);
    pub const KEYC_MOUSEDRAG2_EMPTY: Self = Self(25769804297);
    pub const KEYC_MOUSEDRAG3_EMPTY: Self = Self(25769804553);
    pub const KEYC_MOUSEDRAG6_EMPTY: Self = Self(25769805321);
    pub const KEYC_MOUSEDRAG7_EMPTY: Self = Self(25769805577);
    pub const KEYC_MOUSEDRAG8_EMPTY: Self = Self(25769805833);
    pub const KEYC_MOUSEDRAG9_EMPTY: Self = Self(25769806089);
    pub const KEYC_MOUSEDRAG10_EMPTY: Self = Self(25769806345);
    pub const KEYC_MOUSEDRAG11_EMPTY: Self = Self(25769806601);
    pub const KEYC_MOUSEDRAG_CONTROL0: Self = Self(25769803786);
    pub const KEYC_MOUSEDRAG1_CONTROL0: Self = Self(25769804042);
    pub const KEYC_MOUSEDRAG2_CONTROL0: Self = Self(25769804298);
    pub const KEYC_MOUSEDRAG3_CONTROL0: Self = Self(25769804554);
    pub const KEYC_MOUSEDRAG6_CONTROL0: Self = Self(25769805322);
    pub const KEYC_MOUSEDRAG7_CONTROL0: Self = Self(25769805578);
    pub const KEYC_MOUSEDRAG8_CONTROL0: Self = Self(25769805834);
    pub const KEYC_MOUSEDRAG9_CONTROL0: Self = Self(25769806090);
    pub const KEYC_MOUSEDRAG10_CONTROL0: Self = Self(25769806346);
    pub const KEYC_MOUSEDRAG11_CONTROL0: Self = Self(25769806602);
    pub const KEYC_MOUSEDRAG_CONTROL1: Self = Self(25769803787);
    pub const KEYC_MOUSEDRAG1_CONTROL1: Self = Self(25769804043);
    pub const KEYC_MOUSEDRAG2_CONTROL1: Self = Self(25769804299);
    pub const KEYC_MOUSEDRAG3_CONTROL1: Self = Self(25769804555);
    pub const KEYC_MOUSEDRAG6_CONTROL1: Self = Self(25769805323);
    pub const KEYC_MOUSEDRAG7_CONTROL1: Self = Self(25769805579);
    pub const KEYC_MOUSEDRAG8_CONTROL1: Self = Self(25769805835);
    pub const KEYC_MOUSEDRAG9_CONTROL1: Self = Self(25769806091);
    pub const KEYC_MOUSEDRAG10_CONTROL1: Self = Self(25769806347);
    pub const KEYC_MOUSEDRAG11_CONTROL1: Self = Self(25769806603);
    pub const KEYC_MOUSEDRAG_CONTROL2: Self = Self(25769803788);
    pub const KEYC_MOUSEDRAG1_CONTROL2: Self = Self(25769804044);
    pub const KEYC_MOUSEDRAG2_CONTROL2: Self = Self(25769804300);
    pub const KEYC_MOUSEDRAG3_CONTROL2: Self = Self(25769804556);
    pub const KEYC_MOUSEDRAG6_CONTROL2: Self = Self(25769805324);
    pub const KEYC_MOUSEDRAG7_CONTROL2: Self = Self(25769805580);
    pub const KEYC_MOUSEDRAG8_CONTROL2: Self = Self(25769805836);
    pub const KEYC_MOUSEDRAG9_CONTROL2: Self = Self(25769806092);
    pub const KEYC_MOUSEDRAG10_CONTROL2: Self = Self(25769806348);
    pub const KEYC_MOUSEDRAG11_CONTROL2: Self = Self(25769806604);
    pub const KEYC_MOUSEDRAG_CONTROL3: Self = Self(25769803789);
    pub const KEYC_MOUSEDRAG1_CONTROL3: Self = Self(25769804045);
    pub const KEYC_MOUSEDRAG2_CONTROL3: Self = Self(25769804301);
    pub const KEYC_MOUSEDRAG3_CONTROL3: Self = Self(25769804557);
    pub const KEYC_MOUSEDRAG6_CONTROL3: Self = Self(25769805325);
    pub const KEYC_MOUSEDRAG7_CONTROL3: Self = Self(25769805581);
    pub const KEYC_MOUSEDRAG8_CONTROL3: Self = Self(25769805837);
    pub const KEYC_MOUSEDRAG9_CONTROL3: Self = Self(25769806093);
    pub const KEYC_MOUSEDRAG10_CONTROL3: Self = Self(25769806349);
    pub const KEYC_MOUSEDRAG11_CONTROL3: Self = Self(25769806605);
    pub const KEYC_MOUSEDRAG_CONTROL4: Self = Self(25769803790);
    pub const KEYC_MOUSEDRAG1_CONTROL4: Self = Self(25769804046);
    pub const KEYC_MOUSEDRAG2_CONTROL4: Self = Self(25769804302);
    pub const KEYC_MOUSEDRAG3_CONTROL4: Self = Self(25769804558);
    pub const KEYC_MOUSEDRAG6_CONTROL4: Self = Self(25769805326);
    pub const KEYC_MOUSEDRAG7_CONTROL4: Self = Self(25769805582);
    pub const KEYC_MOUSEDRAG8_CONTROL4: Self = Self(25769805838);
    pub const KEYC_MOUSEDRAG9_CONTROL4: Self = Self(25769806094);
    pub const KEYC_MOUSEDRAG10_CONTROL4: Self = Self(25769806350);
    pub const KEYC_MOUSEDRAG11_CONTROL4: Self = Self(25769806606);
    pub const KEYC_MOUSEDRAG_CONTROL5: Self = Self(25769803791);
    pub const KEYC_MOUSEDRAG1_CONTROL5: Self = Self(25769804047);
    pub const KEYC_MOUSEDRAG2_CONTROL5: Self = Self(25769804303);
    pub const KEYC_MOUSEDRAG3_CONTROL5: Self = Self(25769804559);
    pub const KEYC_MOUSEDRAG6_CONTROL5: Self = Self(25769805327);
    pub const KEYC_MOUSEDRAG7_CONTROL5: Self = Self(25769805583);
    pub const KEYC_MOUSEDRAG8_CONTROL5: Self = Self(25769805839);
    pub const KEYC_MOUSEDRAG9_CONTROL5: Self = Self(25769806095);
    pub const KEYC_MOUSEDRAG10_CONTROL5: Self = Self(25769806351);
    pub const KEYC_MOUSEDRAG11_CONTROL5: Self = Self(25769806607);
    pub const KEYC_MOUSEDRAG_CONTROL6: Self = Self(25769803792);
    pub const KEYC_MOUSEDRAG1_CONTROL6: Self = Self(25769804048);
    pub const KEYC_MOUSEDRAG2_CONTROL6: Self = Self(25769804304);
    pub const KEYC_MOUSEDRAG3_CONTROL6: Self = Self(25769804560);
    pub const KEYC_MOUSEDRAG6_CONTROL6: Self = Self(25769805328);
    pub const KEYC_MOUSEDRAG7_CONTROL6: Self = Self(25769805584);
    pub const KEYC_MOUSEDRAG8_CONTROL6: Self = Self(25769805840);
    pub const KEYC_MOUSEDRAG9_CONTROL6: Self = Self(25769806096);
    pub const KEYC_MOUSEDRAG10_CONTROL6: Self = Self(25769806352);
    pub const KEYC_MOUSEDRAG11_CONTROL6: Self = Self(25769806608);
    pub const KEYC_MOUSEDRAG_CONTROL7: Self = Self(25769803793);
    pub const KEYC_MOUSEDRAG1_CONTROL7: Self = Self(25769804049);
    pub const KEYC_MOUSEDRAG2_CONTROL7: Self = Self(25769804305);
    pub const KEYC_MOUSEDRAG3_CONTROL7: Self = Self(25769804561);
    pub const KEYC_MOUSEDRAG6_CONTROL7: Self = Self(25769805329);
    pub const KEYC_MOUSEDRAG7_CONTROL7: Self = Self(25769805585);
    pub const KEYC_MOUSEDRAG8_CONTROL7: Self = Self(25769805841);
    pub const KEYC_MOUSEDRAG9_CONTROL7: Self = Self(25769806097);
    pub const KEYC_MOUSEDRAG10_CONTROL7: Self = Self(25769806353);
    pub const KEYC_MOUSEDRAG11_CONTROL7: Self = Self(25769806609);
    pub const KEYC_MOUSEDRAG_CONTROL8: Self = Self(25769803794);
    pub const KEYC_MOUSEDRAG1_CONTROL8: Self = Self(25769804050);
    pub const KEYC_MOUSEDRAG2_CONTROL8: Self = Self(25769804306);
    pub const KEYC_MOUSEDRAG3_CONTROL8: Self = Self(25769804562);
    pub const KEYC_MOUSEDRAG6_CONTROL8: Self = Self(25769805330);
    pub const KEYC_MOUSEDRAG7_CONTROL8: Self = Self(25769805586);
    pub const KEYC_MOUSEDRAG8_CONTROL8: Self = Self(25769805842);
    pub const KEYC_MOUSEDRAG9_CONTROL8: Self = Self(25769806098);
    pub const KEYC_MOUSEDRAG10_CONTROL8: Self = Self(25769806354);
    pub const KEYC_MOUSEDRAG11_CONTROL8: Self = Self(25769806610);
    pub const KEYC_MOUSEDRAG_CONTROL9: Self = Self(25769803795);
    pub const KEYC_MOUSEDRAG1_CONTROL9: Self = Self(25769804051);
    pub const KEYC_MOUSEDRAG2_CONTROL9: Self = Self(25769804307);
    pub const KEYC_MOUSEDRAG3_CONTROL9: Self = Self(25769804563);
    pub const KEYC_MOUSEDRAG6_CONTROL9: Self = Self(25769805331);
    pub const KEYC_MOUSEDRAG7_CONTROL9: Self = Self(25769805587);
    pub const KEYC_MOUSEDRAG8_CONTROL9: Self = Self(25769805843);
    pub const KEYC_MOUSEDRAG9_CONTROL9: Self = Self(25769806099);
    pub const KEYC_MOUSEDRAG10_CONTROL9: Self = Self(25769806355);
    pub const KEYC_MOUSEDRAG11_CONTROL9: Self = Self(25769806611);
    pub const KEYC_MOUSEDRAGEND_PANE: Self = Self(30064771072);
    pub const KEYC_MOUSEDRAGEND1_PANE: Self = Self(30064771328);
    pub const KEYC_MOUSEDRAGEND2_PANE: Self = Self(30064771584);
    pub const KEYC_MOUSEDRAGEND3_PANE: Self = Self(30064771840);
    pub const KEYC_MOUSEDRAGEND6_PANE: Self = Self(30064772608);
    pub const KEYC_MOUSEDRAGEND7_PANE: Self = Self(30064772864);
    pub const KEYC_MOUSEDRAGEND8_PANE: Self = Self(30064773120);
    pub const KEYC_MOUSEDRAGEND9_PANE: Self = Self(30064773376);
    pub const KEYC_MOUSEDRAGEND10_PANE: Self = Self(30064773632);
    pub const KEYC_MOUSEDRAGEND11_PANE: Self = Self(30064773888);
    pub const KEYC_MOUSEDRAGEND_STATUS: Self = Self(30064771073);
    pub const KEYC_MOUSEDRAGEND1_STATUS: Self = Self(30064771329);
    pub const KEYC_MOUSEDRAGEND2_STATUS: Self = Self(30064771585);
    pub const KEYC_MOUSEDRAGEND3_STATUS: Self = Self(30064771841);
    pub const KEYC_MOUSEDRAGEND6_STATUS: Self = Self(30064772609);
    pub const KEYC_MOUSEDRAGEND7_STATUS: Self = Self(30064772865);
    pub const KEYC_MOUSEDRAGEND8_STATUS: Self = Self(30064773121);
    pub const KEYC_MOUSEDRAGEND9_STATUS: Self = Self(30064773377);
    pub const KEYC_MOUSEDRAGEND10_STATUS: Self = Self(30064773633);
    pub const KEYC_MOUSEDRAGEND11_STATUS: Self = Self(30064773889);
    pub const KEYC_MOUSEDRAGEND_STATUS_LEFT: Self = Self(30064771074);
    pub const KEYC_MOUSEDRAGEND1_STATUS_LEFT: Self = Self(30064771330);
    pub const KEYC_MOUSEDRAGEND2_STATUS_LEFT: Self = Self(30064771586);
    pub const KEYC_MOUSEDRAGEND3_STATUS_LEFT: Self = Self(30064771842);
    pub const KEYC_MOUSEDRAGEND6_STATUS_LEFT: Self = Self(30064772610);
    pub const KEYC_MOUSEDRAGEND7_STATUS_LEFT: Self = Self(30064772866);
    pub const KEYC_MOUSEDRAGEND8_STATUS_LEFT: Self = Self(30064773122);
    pub const KEYC_MOUSEDRAGEND9_STATUS_LEFT: Self = Self(30064773378);
    pub const KEYC_MOUSEDRAGEND10_STATUS_LEFT: Self = Self(30064773634);
    pub const KEYC_MOUSEDRAGEND11_STATUS_LEFT: Self = Self(30064773890);
    pub const KEYC_MOUSEDRAGEND_STATUS_RIGHT: Self = Self(30064771075);
    pub const KEYC_MOUSEDRAGEND1_STATUS_RIGHT: Self = Self(30064771331);
    pub const KEYC_MOUSEDRAGEND2_STATUS_RIGHT: Self = Self(30064771587);
    pub const KEYC_MOUSEDRAGEND3_STATUS_RIGHT: Self = Self(30064771843);
    pub const KEYC_MOUSEDRAGEND6_STATUS_RIGHT: Self = Self(30064772611);
    pub const KEYC_MOUSEDRAGEND7_STATUS_RIGHT: Self = Self(30064772867);
    pub const KEYC_MOUSEDRAGEND8_STATUS_RIGHT: Self = Self(30064773123);
    pub const KEYC_MOUSEDRAGEND9_STATUS_RIGHT: Self = Self(30064773379);
    pub const KEYC_MOUSEDRAGEND10_STATUS_RIGHT: Self = Self(30064773635);
    pub const KEYC_MOUSEDRAGEND11_STATUS_RIGHT: Self = Self(30064773891);
    pub const KEYC_MOUSEDRAGEND_STATUS_DEFAULT: Self = Self(30064771076);
    pub const KEYC_MOUSEDRAGEND1_STATUS_DEFAULT: Self = Self(30064771332);
    pub const KEYC_MOUSEDRAGEND2_STATUS_DEFAULT: Self = Self(30064771588);
    pub const KEYC_MOUSEDRAGEND3_STATUS_DEFAULT: Self = Self(30064771844);
    pub const KEYC_MOUSEDRAGEND6_STATUS_DEFAULT: Self = Self(30064772612);
    pub const KEYC_MOUSEDRAGEND7_STATUS_DEFAULT: Self = Self(30064772868);
    pub const KEYC_MOUSEDRAGEND8_STATUS_DEFAULT: Self = Self(30064773124);
    pub const KEYC_MOUSEDRAGEND9_STATUS_DEFAULT: Self = Self(30064773380);
    pub const KEYC_MOUSEDRAGEND10_STATUS_DEFAULT: Self = Self(30064773636);
    pub const KEYC_MOUSEDRAGEND11_STATUS_DEFAULT: Self = Self(30064773892);
    pub const KEYC_MOUSEDRAGEND_BORDER: Self = Self(30064771077);
    pub const KEYC_MOUSEDRAGEND1_BORDER: Self = Self(30064771333);
    pub const KEYC_MOUSEDRAGEND2_BORDER: Self = Self(30064771589);
    pub const KEYC_MOUSEDRAGEND3_BORDER: Self = Self(30064771845);
    pub const KEYC_MOUSEDRAGEND6_BORDER: Self = Self(30064772613);
    pub const KEYC_MOUSEDRAGEND7_BORDER: Self = Self(30064772869);
    pub const KEYC_MOUSEDRAGEND8_BORDER: Self = Self(30064773125);
    pub const KEYC_MOUSEDRAGEND9_BORDER: Self = Self(30064773381);
    pub const KEYC_MOUSEDRAGEND10_BORDER: Self = Self(30064773637);
    pub const KEYC_MOUSEDRAGEND11_BORDER: Self = Self(30064773893);
    pub const KEYC_MOUSEDRAGEND_SCROLLBAR_UP: Self = Self(30064771078);
    pub const KEYC_MOUSEDRAGEND1_SCROLLBAR_UP: Self = Self(30064771334);
    pub const KEYC_MOUSEDRAGEND2_SCROLLBAR_UP: Self = Self(30064771590);
    pub const KEYC_MOUSEDRAGEND3_SCROLLBAR_UP: Self = Self(30064771846);
    pub const KEYC_MOUSEDRAGEND6_SCROLLBAR_UP: Self = Self(30064772614);
    pub const KEYC_MOUSEDRAGEND7_SCROLLBAR_UP: Self = Self(30064772870);
    pub const KEYC_MOUSEDRAGEND8_SCROLLBAR_UP: Self = Self(30064773126);
    pub const KEYC_MOUSEDRAGEND9_SCROLLBAR_UP: Self = Self(30064773382);
    pub const KEYC_MOUSEDRAGEND10_SCROLLBAR_UP: Self = Self(30064773638);
    pub const KEYC_MOUSEDRAGEND11_SCROLLBAR_UP: Self = Self(30064773894);
    pub const KEYC_MOUSEDRAGEND_SCROLLBAR_SLIDER: Self = Self(30064771079);
    pub const KEYC_MOUSEDRAGEND1_SCROLLBAR_SLIDER: Self = Self(30064771335);
    pub const KEYC_MOUSEDRAGEND2_SCROLLBAR_SLIDER: Self = Self(30064771591);
    pub const KEYC_MOUSEDRAGEND3_SCROLLBAR_SLIDER: Self = Self(30064771847);
    pub const KEYC_MOUSEDRAGEND6_SCROLLBAR_SLIDER: Self = Self(30064772615);
    pub const KEYC_MOUSEDRAGEND7_SCROLLBAR_SLIDER: Self = Self(30064772871);
    pub const KEYC_MOUSEDRAGEND8_SCROLLBAR_SLIDER: Self = Self(30064773127);
    pub const KEYC_MOUSEDRAGEND9_SCROLLBAR_SLIDER: Self = Self(30064773383);
    pub const KEYC_MOUSEDRAGEND10_SCROLLBAR_SLIDER: Self = Self(30064773639);
    pub const KEYC_MOUSEDRAGEND11_SCROLLBAR_SLIDER: Self = Self(30064773895);
    pub const KEYC_MOUSEDRAGEND_SCROLLBAR_DOWN: Self = Self(30064771080);
    pub const KEYC_MOUSEDRAGEND1_SCROLLBAR_DOWN: Self = Self(30064771336);
    pub const KEYC_MOUSEDRAGEND2_SCROLLBAR_DOWN: Self = Self(30064771592);
    pub const KEYC_MOUSEDRAGEND3_SCROLLBAR_DOWN: Self = Self(30064771848);
    pub const KEYC_MOUSEDRAGEND6_SCROLLBAR_DOWN: Self = Self(30064772616);
    pub const KEYC_MOUSEDRAGEND7_SCROLLBAR_DOWN: Self = Self(30064772872);
    pub const KEYC_MOUSEDRAGEND8_SCROLLBAR_DOWN: Self = Self(30064773128);
    pub const KEYC_MOUSEDRAGEND9_SCROLLBAR_DOWN: Self = Self(30064773384);
    pub const KEYC_MOUSEDRAGEND10_SCROLLBAR_DOWN: Self = Self(30064773640);
    pub const KEYC_MOUSEDRAGEND11_SCROLLBAR_DOWN: Self = Self(30064773896);
    pub const KEYC_MOUSEDRAGEND_EMPTY: Self = Self(30064771081);
    pub const KEYC_MOUSEDRAGEND1_EMPTY: Self = Self(30064771337);
    pub const KEYC_MOUSEDRAGEND2_EMPTY: Self = Self(30064771593);
    pub const KEYC_MOUSEDRAGEND3_EMPTY: Self = Self(30064771849);
    pub const KEYC_MOUSEDRAGEND6_EMPTY: Self = Self(30064772617);
    pub const KEYC_MOUSEDRAGEND7_EMPTY: Self = Self(30064772873);
    pub const KEYC_MOUSEDRAGEND8_EMPTY: Self = Self(30064773129);
    pub const KEYC_MOUSEDRAGEND9_EMPTY: Self = Self(30064773385);
    pub const KEYC_MOUSEDRAGEND10_EMPTY: Self = Self(30064773641);
    pub const KEYC_MOUSEDRAGEND11_EMPTY: Self = Self(30064773897);
    pub const KEYC_MOUSEDRAGEND_CONTROL0: Self = Self(30064771082);
    pub const KEYC_MOUSEDRAGEND1_CONTROL0: Self = Self(30064771338);
    pub const KEYC_MOUSEDRAGEND2_CONTROL0: Self = Self(30064771594);
    pub const KEYC_MOUSEDRAGEND3_CONTROL0: Self = Self(30064771850);
    pub const KEYC_MOUSEDRAGEND6_CONTROL0: Self = Self(30064772618);
    pub const KEYC_MOUSEDRAGEND7_CONTROL0: Self = Self(30064772874);
    pub const KEYC_MOUSEDRAGEND8_CONTROL0: Self = Self(30064773130);
    pub const KEYC_MOUSEDRAGEND9_CONTROL0: Self = Self(30064773386);
    pub const KEYC_MOUSEDRAGEND10_CONTROL0: Self = Self(30064773642);
    pub const KEYC_MOUSEDRAGEND11_CONTROL0: Self = Self(30064773898);
    pub const KEYC_MOUSEDRAGEND_CONTROL1: Self = Self(30064771083);
    pub const KEYC_MOUSEDRAGEND1_CONTROL1: Self = Self(30064771339);
    pub const KEYC_MOUSEDRAGEND2_CONTROL1: Self = Self(30064771595);
    pub const KEYC_MOUSEDRAGEND3_CONTROL1: Self = Self(30064771851);
    pub const KEYC_MOUSEDRAGEND6_CONTROL1: Self = Self(30064772619);
    pub const KEYC_MOUSEDRAGEND7_CONTROL1: Self = Self(30064772875);
    pub const KEYC_MOUSEDRAGEND8_CONTROL1: Self = Self(30064773131);
    pub const KEYC_MOUSEDRAGEND9_CONTROL1: Self = Self(30064773387);
    pub const KEYC_MOUSEDRAGEND10_CONTROL1: Self = Self(30064773643);
    pub const KEYC_MOUSEDRAGEND11_CONTROL1: Self = Self(30064773899);
    pub const KEYC_MOUSEDRAGEND_CONTROL2: Self = Self(30064771084);
    pub const KEYC_MOUSEDRAGEND1_CONTROL2: Self = Self(30064771340);
    pub const KEYC_MOUSEDRAGEND2_CONTROL2: Self = Self(30064771596);
    pub const KEYC_MOUSEDRAGEND3_CONTROL2: Self = Self(30064771852);
    pub const KEYC_MOUSEDRAGEND6_CONTROL2: Self = Self(30064772620);
    pub const KEYC_MOUSEDRAGEND7_CONTROL2: Self = Self(30064772876);
    pub const KEYC_MOUSEDRAGEND8_CONTROL2: Self = Self(30064773132);
    pub const KEYC_MOUSEDRAGEND9_CONTROL2: Self = Self(30064773388);
    pub const KEYC_MOUSEDRAGEND10_CONTROL2: Self = Self(30064773644);
    pub const KEYC_MOUSEDRAGEND11_CONTROL2: Self = Self(30064773900);
    pub const KEYC_MOUSEDRAGEND_CONTROL3: Self = Self(30064771085);
    pub const KEYC_MOUSEDRAGEND1_CONTROL3: Self = Self(30064771341);
    pub const KEYC_MOUSEDRAGEND2_CONTROL3: Self = Self(30064771597);
    pub const KEYC_MOUSEDRAGEND3_CONTROL3: Self = Self(30064771853);
    pub const KEYC_MOUSEDRAGEND6_CONTROL3: Self = Self(30064772621);
    pub const KEYC_MOUSEDRAGEND7_CONTROL3: Self = Self(30064772877);
    pub const KEYC_MOUSEDRAGEND8_CONTROL3: Self = Self(30064773133);
    pub const KEYC_MOUSEDRAGEND9_CONTROL3: Self = Self(30064773389);
    pub const KEYC_MOUSEDRAGEND10_CONTROL3: Self = Self(30064773645);
    pub const KEYC_MOUSEDRAGEND11_CONTROL3: Self = Self(30064773901);
    pub const KEYC_MOUSEDRAGEND_CONTROL4: Self = Self(30064771086);
    pub const KEYC_MOUSEDRAGEND1_CONTROL4: Self = Self(30064771342);
    pub const KEYC_MOUSEDRAGEND2_CONTROL4: Self = Self(30064771598);
    pub const KEYC_MOUSEDRAGEND3_CONTROL4: Self = Self(30064771854);
    pub const KEYC_MOUSEDRAGEND6_CONTROL4: Self = Self(30064772622);
    pub const KEYC_MOUSEDRAGEND7_CONTROL4: Self = Self(30064772878);
    pub const KEYC_MOUSEDRAGEND8_CONTROL4: Self = Self(30064773134);
    pub const KEYC_MOUSEDRAGEND9_CONTROL4: Self = Self(30064773390);
    pub const KEYC_MOUSEDRAGEND10_CONTROL4: Self = Self(30064773646);
    pub const KEYC_MOUSEDRAGEND11_CONTROL4: Self = Self(30064773902);
    pub const KEYC_MOUSEDRAGEND_CONTROL5: Self = Self(30064771087);
    pub const KEYC_MOUSEDRAGEND1_CONTROL5: Self = Self(30064771343);
    pub const KEYC_MOUSEDRAGEND2_CONTROL5: Self = Self(30064771599);
    pub const KEYC_MOUSEDRAGEND3_CONTROL5: Self = Self(30064771855);
    pub const KEYC_MOUSEDRAGEND6_CONTROL5: Self = Self(30064772623);
    pub const KEYC_MOUSEDRAGEND7_CONTROL5: Self = Self(30064772879);
    pub const KEYC_MOUSEDRAGEND8_CONTROL5: Self = Self(30064773135);
    pub const KEYC_MOUSEDRAGEND9_CONTROL5: Self = Self(30064773391);
    pub const KEYC_MOUSEDRAGEND10_CONTROL5: Self = Self(30064773647);
    pub const KEYC_MOUSEDRAGEND11_CONTROL5: Self = Self(30064773903);
    pub const KEYC_MOUSEDRAGEND_CONTROL6: Self = Self(30064771088);
    pub const KEYC_MOUSEDRAGEND1_CONTROL6: Self = Self(30064771344);
    pub const KEYC_MOUSEDRAGEND2_CONTROL6: Self = Self(30064771600);
    pub const KEYC_MOUSEDRAGEND3_CONTROL6: Self = Self(30064771856);
    pub const KEYC_MOUSEDRAGEND6_CONTROL6: Self = Self(30064772624);
    pub const KEYC_MOUSEDRAGEND7_CONTROL6: Self = Self(30064772880);
    pub const KEYC_MOUSEDRAGEND8_CONTROL6: Self = Self(30064773136);
    pub const KEYC_MOUSEDRAGEND9_CONTROL6: Self = Self(30064773392);
    pub const KEYC_MOUSEDRAGEND10_CONTROL6: Self = Self(30064773648);
    pub const KEYC_MOUSEDRAGEND11_CONTROL6: Self = Self(30064773904);
    pub const KEYC_MOUSEDRAGEND_CONTROL7: Self = Self(30064771089);
    pub const KEYC_MOUSEDRAGEND1_CONTROL7: Self = Self(30064771345);
    pub const KEYC_MOUSEDRAGEND2_CONTROL7: Self = Self(30064771601);
    pub const KEYC_MOUSEDRAGEND3_CONTROL7: Self = Self(30064771857);
    pub const KEYC_MOUSEDRAGEND6_CONTROL7: Self = Self(30064772625);
    pub const KEYC_MOUSEDRAGEND7_CONTROL7: Self = Self(30064772881);
    pub const KEYC_MOUSEDRAGEND8_CONTROL7: Self = Self(30064773137);
    pub const KEYC_MOUSEDRAGEND9_CONTROL7: Self = Self(30064773393);
    pub const KEYC_MOUSEDRAGEND10_CONTROL7: Self = Self(30064773649);
    pub const KEYC_MOUSEDRAGEND11_CONTROL7: Self = Self(30064773905);
    pub const KEYC_MOUSEDRAGEND_CONTROL8: Self = Self(30064771090);
    pub const KEYC_MOUSEDRAGEND1_CONTROL8: Self = Self(30064771346);
    pub const KEYC_MOUSEDRAGEND2_CONTROL8: Self = Self(30064771602);
    pub const KEYC_MOUSEDRAGEND3_CONTROL8: Self = Self(30064771858);
    pub const KEYC_MOUSEDRAGEND6_CONTROL8: Self = Self(30064772626);
    pub const KEYC_MOUSEDRAGEND7_CONTROL8: Self = Self(30064772882);
    pub const KEYC_MOUSEDRAGEND8_CONTROL8: Self = Self(30064773138);
    pub const KEYC_MOUSEDRAGEND9_CONTROL8: Self = Self(30064773394);
    pub const KEYC_MOUSEDRAGEND10_CONTROL8: Self = Self(30064773650);
    pub const KEYC_MOUSEDRAGEND11_CONTROL8: Self = Self(30064773906);
    pub const KEYC_MOUSEDRAGEND_CONTROL9: Self = Self(30064771091);
    pub const KEYC_MOUSEDRAGEND1_CONTROL9: Self = Self(30064771347);
    pub const KEYC_MOUSEDRAGEND2_CONTROL9: Self = Self(30064771603);
    pub const KEYC_MOUSEDRAGEND3_CONTROL9: Self = Self(30064771859);
    pub const KEYC_MOUSEDRAGEND6_CONTROL9: Self = Self(30064772627);
    pub const KEYC_MOUSEDRAGEND7_CONTROL9: Self = Self(30064772883);
    pub const KEYC_MOUSEDRAGEND8_CONTROL9: Self = Self(30064773139);
    pub const KEYC_MOUSEDRAGEND9_CONTROL9: Self = Self(30064773395);
    pub const KEYC_MOUSEDRAGEND10_CONTROL9: Self = Self(30064773651);
    pub const KEYC_MOUSEDRAGEND11_CONTROL9: Self = Self(30064773907);
    pub const KEYC_SECONDCLICK_PANE: Self = Self(42949672960);
    pub const KEYC_SECONDCLICK1_PANE: Self = Self(42949673216);
    pub const KEYC_SECONDCLICK2_PANE: Self = Self(42949673472);
    pub const KEYC_SECONDCLICK3_PANE: Self = Self(42949673728);
    pub const KEYC_SECONDCLICK6_PANE: Self = Self(42949674496);
    pub const KEYC_SECONDCLICK7_PANE: Self = Self(42949674752);
    pub const KEYC_SECONDCLICK8_PANE: Self = Self(42949675008);
    pub const KEYC_SECONDCLICK9_PANE: Self = Self(42949675264);
    pub const KEYC_SECONDCLICK10_PANE: Self = Self(42949675520);
    pub const KEYC_SECONDCLICK11_PANE: Self = Self(42949675776);
    pub const KEYC_SECONDCLICK_STATUS: Self = Self(42949672961);
    pub const KEYC_SECONDCLICK1_STATUS: Self = Self(42949673217);
    pub const KEYC_SECONDCLICK2_STATUS: Self = Self(42949673473);
    pub const KEYC_SECONDCLICK3_STATUS: Self = Self(42949673729);
    pub const KEYC_SECONDCLICK6_STATUS: Self = Self(42949674497);
    pub const KEYC_SECONDCLICK7_STATUS: Self = Self(42949674753);
    pub const KEYC_SECONDCLICK8_STATUS: Self = Self(42949675009);
    pub const KEYC_SECONDCLICK9_STATUS: Self = Self(42949675265);
    pub const KEYC_SECONDCLICK10_STATUS: Self = Self(42949675521);
    pub const KEYC_SECONDCLICK11_STATUS: Self = Self(42949675777);
    pub const KEYC_SECONDCLICK_STATUS_LEFT: Self = Self(42949672962);
    pub const KEYC_SECONDCLICK1_STATUS_LEFT: Self = Self(42949673218);
    pub const KEYC_SECONDCLICK2_STATUS_LEFT: Self = Self(42949673474);
    pub const KEYC_SECONDCLICK3_STATUS_LEFT: Self = Self(42949673730);
    pub const KEYC_SECONDCLICK6_STATUS_LEFT: Self = Self(42949674498);
    pub const KEYC_SECONDCLICK7_STATUS_LEFT: Self = Self(42949674754);
    pub const KEYC_SECONDCLICK8_STATUS_LEFT: Self = Self(42949675010);
    pub const KEYC_SECONDCLICK9_STATUS_LEFT: Self = Self(42949675266);
    pub const KEYC_SECONDCLICK10_STATUS_LEFT: Self = Self(42949675522);
    pub const KEYC_SECONDCLICK11_STATUS_LEFT: Self = Self(42949675778);
    pub const KEYC_SECONDCLICK_STATUS_RIGHT: Self = Self(42949672963);
    pub const KEYC_SECONDCLICK1_STATUS_RIGHT: Self = Self(42949673219);
    pub const KEYC_SECONDCLICK2_STATUS_RIGHT: Self = Self(42949673475);
    pub const KEYC_SECONDCLICK3_STATUS_RIGHT: Self = Self(42949673731);
    pub const KEYC_SECONDCLICK6_STATUS_RIGHT: Self = Self(42949674499);
    pub const KEYC_SECONDCLICK7_STATUS_RIGHT: Self = Self(42949674755);
    pub const KEYC_SECONDCLICK8_STATUS_RIGHT: Self = Self(42949675011);
    pub const KEYC_SECONDCLICK9_STATUS_RIGHT: Self = Self(42949675267);
    pub const KEYC_SECONDCLICK10_STATUS_RIGHT: Self = Self(42949675523);
    pub const KEYC_SECONDCLICK11_STATUS_RIGHT: Self = Self(42949675779);
    pub const KEYC_SECONDCLICK_STATUS_DEFAULT: Self = Self(42949672964);
    pub const KEYC_SECONDCLICK1_STATUS_DEFAULT: Self = Self(42949673220);
    pub const KEYC_SECONDCLICK2_STATUS_DEFAULT: Self = Self(42949673476);
    pub const KEYC_SECONDCLICK3_STATUS_DEFAULT: Self = Self(42949673732);
    pub const KEYC_SECONDCLICK6_STATUS_DEFAULT: Self = Self(42949674500);
    pub const KEYC_SECONDCLICK7_STATUS_DEFAULT: Self = Self(42949674756);
    pub const KEYC_SECONDCLICK8_STATUS_DEFAULT: Self = Self(42949675012);
    pub const KEYC_SECONDCLICK9_STATUS_DEFAULT: Self = Self(42949675268);
    pub const KEYC_SECONDCLICK10_STATUS_DEFAULT: Self = Self(42949675524);
    pub const KEYC_SECONDCLICK11_STATUS_DEFAULT: Self = Self(42949675780);
    pub const KEYC_SECONDCLICK_BORDER: Self = Self(42949672965);
    pub const KEYC_SECONDCLICK1_BORDER: Self = Self(42949673221);
    pub const KEYC_SECONDCLICK2_BORDER: Self = Self(42949673477);
    pub const KEYC_SECONDCLICK3_BORDER: Self = Self(42949673733);
    pub const KEYC_SECONDCLICK6_BORDER: Self = Self(42949674501);
    pub const KEYC_SECONDCLICK7_BORDER: Self = Self(42949674757);
    pub const KEYC_SECONDCLICK8_BORDER: Self = Self(42949675013);
    pub const KEYC_SECONDCLICK9_BORDER: Self = Self(42949675269);
    pub const KEYC_SECONDCLICK10_BORDER: Self = Self(42949675525);
    pub const KEYC_SECONDCLICK11_BORDER: Self = Self(42949675781);
    pub const KEYC_SECONDCLICK_SCROLLBAR_UP: Self = Self(42949672966);
    pub const KEYC_SECONDCLICK1_SCROLLBAR_UP: Self = Self(42949673222);
    pub const KEYC_SECONDCLICK2_SCROLLBAR_UP: Self = Self(42949673478);
    pub const KEYC_SECONDCLICK3_SCROLLBAR_UP: Self = Self(42949673734);
    pub const KEYC_SECONDCLICK6_SCROLLBAR_UP: Self = Self(42949674502);
    pub const KEYC_SECONDCLICK7_SCROLLBAR_UP: Self = Self(42949674758);
    pub const KEYC_SECONDCLICK8_SCROLLBAR_UP: Self = Self(42949675014);
    pub const KEYC_SECONDCLICK9_SCROLLBAR_UP: Self = Self(42949675270);
    pub const KEYC_SECONDCLICK10_SCROLLBAR_UP: Self = Self(42949675526);
    pub const KEYC_SECONDCLICK11_SCROLLBAR_UP: Self = Self(42949675782);
    pub const KEYC_SECONDCLICK_SCROLLBAR_SLIDER: Self = Self(42949672967);
    pub const KEYC_SECONDCLICK1_SCROLLBAR_SLIDER: Self = Self(42949673223);
    pub const KEYC_SECONDCLICK2_SCROLLBAR_SLIDER: Self = Self(42949673479);
    pub const KEYC_SECONDCLICK3_SCROLLBAR_SLIDER: Self = Self(42949673735);
    pub const KEYC_SECONDCLICK6_SCROLLBAR_SLIDER: Self = Self(42949674503);
    pub const KEYC_SECONDCLICK7_SCROLLBAR_SLIDER: Self = Self(42949674759);
    pub const KEYC_SECONDCLICK8_SCROLLBAR_SLIDER: Self = Self(42949675015);
    pub const KEYC_SECONDCLICK9_SCROLLBAR_SLIDER: Self = Self(42949675271);
    pub const KEYC_SECONDCLICK10_SCROLLBAR_SLIDER: Self = Self(42949675527);
    pub const KEYC_SECONDCLICK11_SCROLLBAR_SLIDER: Self = Self(42949675783);
    pub const KEYC_SECONDCLICK_SCROLLBAR_DOWN: Self = Self(42949672968);
    pub const KEYC_SECONDCLICK1_SCROLLBAR_DOWN: Self = Self(42949673224);
    pub const KEYC_SECONDCLICK2_SCROLLBAR_DOWN: Self = Self(42949673480);
    pub const KEYC_SECONDCLICK3_SCROLLBAR_DOWN: Self = Self(42949673736);
    pub const KEYC_SECONDCLICK6_SCROLLBAR_DOWN: Self = Self(42949674504);
    pub const KEYC_SECONDCLICK7_SCROLLBAR_DOWN: Self = Self(42949674760);
    pub const KEYC_SECONDCLICK8_SCROLLBAR_DOWN: Self = Self(42949675016);
    pub const KEYC_SECONDCLICK9_SCROLLBAR_DOWN: Self = Self(42949675272);
    pub const KEYC_SECONDCLICK10_SCROLLBAR_DOWN: Self = Self(42949675528);
    pub const KEYC_SECONDCLICK11_SCROLLBAR_DOWN: Self = Self(42949675784);
    pub const KEYC_SECONDCLICK_EMPTY: Self = Self(42949672969);
    pub const KEYC_SECONDCLICK1_EMPTY: Self = Self(42949673225);
    pub const KEYC_SECONDCLICK2_EMPTY: Self = Self(42949673481);
    pub const KEYC_SECONDCLICK3_EMPTY: Self = Self(42949673737);
    pub const KEYC_SECONDCLICK6_EMPTY: Self = Self(42949674505);
    pub const KEYC_SECONDCLICK7_EMPTY: Self = Self(42949674761);
    pub const KEYC_SECONDCLICK8_EMPTY: Self = Self(42949675017);
    pub const KEYC_SECONDCLICK9_EMPTY: Self = Self(42949675273);
    pub const KEYC_SECONDCLICK10_EMPTY: Self = Self(42949675529);
    pub const KEYC_SECONDCLICK11_EMPTY: Self = Self(42949675785);
    pub const KEYC_SECONDCLICK_CONTROL0: Self = Self(42949672970);
    pub const KEYC_SECONDCLICK1_CONTROL0: Self = Self(42949673226);
    pub const KEYC_SECONDCLICK2_CONTROL0: Self = Self(42949673482);
    pub const KEYC_SECONDCLICK3_CONTROL0: Self = Self(42949673738);
    pub const KEYC_SECONDCLICK6_CONTROL0: Self = Self(42949674506);
    pub const KEYC_SECONDCLICK7_CONTROL0: Self = Self(42949674762);
    pub const KEYC_SECONDCLICK8_CONTROL0: Self = Self(42949675018);
    pub const KEYC_SECONDCLICK9_CONTROL0: Self = Self(42949675274);
    pub const KEYC_SECONDCLICK10_CONTROL0: Self = Self(42949675530);
    pub const KEYC_SECONDCLICK11_CONTROL0: Self = Self(42949675786);
    pub const KEYC_SECONDCLICK_CONTROL1: Self = Self(42949672971);
    pub const KEYC_SECONDCLICK1_CONTROL1: Self = Self(42949673227);
    pub const KEYC_SECONDCLICK2_CONTROL1: Self = Self(42949673483);
    pub const KEYC_SECONDCLICK3_CONTROL1: Self = Self(42949673739);
    pub const KEYC_SECONDCLICK6_CONTROL1: Self = Self(42949674507);
    pub const KEYC_SECONDCLICK7_CONTROL1: Self = Self(42949674763);
    pub const KEYC_SECONDCLICK8_CONTROL1: Self = Self(42949675019);
    pub const KEYC_SECONDCLICK9_CONTROL1: Self = Self(42949675275);
    pub const KEYC_SECONDCLICK10_CONTROL1: Self = Self(42949675531);
    pub const KEYC_SECONDCLICK11_CONTROL1: Self = Self(42949675787);
    pub const KEYC_SECONDCLICK_CONTROL2: Self = Self(42949672972);
    pub const KEYC_SECONDCLICK1_CONTROL2: Self = Self(42949673228);
    pub const KEYC_SECONDCLICK2_CONTROL2: Self = Self(42949673484);
    pub const KEYC_SECONDCLICK3_CONTROL2: Self = Self(42949673740);
    pub const KEYC_SECONDCLICK6_CONTROL2: Self = Self(42949674508);
    pub const KEYC_SECONDCLICK7_CONTROL2: Self = Self(42949674764);
    pub const KEYC_SECONDCLICK8_CONTROL2: Self = Self(42949675020);
    pub const KEYC_SECONDCLICK9_CONTROL2: Self = Self(42949675276);
    pub const KEYC_SECONDCLICK10_CONTROL2: Self = Self(42949675532);
    pub const KEYC_SECONDCLICK11_CONTROL2: Self = Self(42949675788);
    pub const KEYC_SECONDCLICK_CONTROL3: Self = Self(42949672973);
    pub const KEYC_SECONDCLICK1_CONTROL3: Self = Self(42949673229);
    pub const KEYC_SECONDCLICK2_CONTROL3: Self = Self(42949673485);
    pub const KEYC_SECONDCLICK3_CONTROL3: Self = Self(42949673741);
    pub const KEYC_SECONDCLICK6_CONTROL3: Self = Self(42949674509);
    pub const KEYC_SECONDCLICK7_CONTROL3: Self = Self(42949674765);
    pub const KEYC_SECONDCLICK8_CONTROL3: Self = Self(42949675021);
    pub const KEYC_SECONDCLICK9_CONTROL3: Self = Self(42949675277);
    pub const KEYC_SECONDCLICK10_CONTROL3: Self = Self(42949675533);
    pub const KEYC_SECONDCLICK11_CONTROL3: Self = Self(42949675789);
    pub const KEYC_SECONDCLICK_CONTROL4: Self = Self(42949672974);
    pub const KEYC_SECONDCLICK1_CONTROL4: Self = Self(42949673230);
    pub const KEYC_SECONDCLICK2_CONTROL4: Self = Self(42949673486);
    pub const KEYC_SECONDCLICK3_CONTROL4: Self = Self(42949673742);
    pub const KEYC_SECONDCLICK6_CONTROL4: Self = Self(42949674510);
    pub const KEYC_SECONDCLICK7_CONTROL4: Self = Self(42949674766);
    pub const KEYC_SECONDCLICK8_CONTROL4: Self = Self(42949675022);
    pub const KEYC_SECONDCLICK9_CONTROL4: Self = Self(42949675278);
    pub const KEYC_SECONDCLICK10_CONTROL4: Self = Self(42949675534);
    pub const KEYC_SECONDCLICK11_CONTROL4: Self = Self(42949675790);
    pub const KEYC_SECONDCLICK_CONTROL5: Self = Self(42949672975);
    pub const KEYC_SECONDCLICK1_CONTROL5: Self = Self(42949673231);
    pub const KEYC_SECONDCLICK2_CONTROL5: Self = Self(42949673487);
    pub const KEYC_SECONDCLICK3_CONTROL5: Self = Self(42949673743);
    pub const KEYC_SECONDCLICK6_CONTROL5: Self = Self(42949674511);
    pub const KEYC_SECONDCLICK7_CONTROL5: Self = Self(42949674767);
    pub const KEYC_SECONDCLICK8_CONTROL5: Self = Self(42949675023);
    pub const KEYC_SECONDCLICK9_CONTROL5: Self = Self(42949675279);
    pub const KEYC_SECONDCLICK10_CONTROL5: Self = Self(42949675535);
    pub const KEYC_SECONDCLICK11_CONTROL5: Self = Self(42949675791);
    pub const KEYC_SECONDCLICK_CONTROL6: Self = Self(42949672976);
    pub const KEYC_SECONDCLICK1_CONTROL6: Self = Self(42949673232);
    pub const KEYC_SECONDCLICK2_CONTROL6: Self = Self(42949673488);
    pub const KEYC_SECONDCLICK3_CONTROL6: Self = Self(42949673744);
    pub const KEYC_SECONDCLICK6_CONTROL6: Self = Self(42949674512);
    pub const KEYC_SECONDCLICK7_CONTROL6: Self = Self(42949674768);
    pub const KEYC_SECONDCLICK8_CONTROL6: Self = Self(42949675024);
    pub const KEYC_SECONDCLICK9_CONTROL6: Self = Self(42949675280);
    pub const KEYC_SECONDCLICK10_CONTROL6: Self = Self(42949675536);
    pub const KEYC_SECONDCLICK11_CONTROL6: Self = Self(42949675792);
    pub const KEYC_SECONDCLICK_CONTROL7: Self = Self(42949672977);
    pub const KEYC_SECONDCLICK1_CONTROL7: Self = Self(42949673233);
    pub const KEYC_SECONDCLICK2_CONTROL7: Self = Self(42949673489);
    pub const KEYC_SECONDCLICK3_CONTROL7: Self = Self(42949673745);
    pub const KEYC_SECONDCLICK6_CONTROL7: Self = Self(42949674513);
    pub const KEYC_SECONDCLICK7_CONTROL7: Self = Self(42949674769);
    pub const KEYC_SECONDCLICK8_CONTROL7: Self = Self(42949675025);
    pub const KEYC_SECONDCLICK9_CONTROL7: Self = Self(42949675281);
    pub const KEYC_SECONDCLICK10_CONTROL7: Self = Self(42949675537);
    pub const KEYC_SECONDCLICK11_CONTROL7: Self = Self(42949675793);
    pub const KEYC_SECONDCLICK_CONTROL8: Self = Self(42949672978);
    pub const KEYC_SECONDCLICK1_CONTROL8: Self = Self(42949673234);
    pub const KEYC_SECONDCLICK2_CONTROL8: Self = Self(42949673490);
    pub const KEYC_SECONDCLICK3_CONTROL8: Self = Self(42949673746);
    pub const KEYC_SECONDCLICK6_CONTROL8: Self = Self(42949674514);
    pub const KEYC_SECONDCLICK7_CONTROL8: Self = Self(42949674770);
    pub const KEYC_SECONDCLICK8_CONTROL8: Self = Self(42949675026);
    pub const KEYC_SECONDCLICK9_CONTROL8: Self = Self(42949675282);
    pub const KEYC_SECONDCLICK10_CONTROL8: Self = Self(42949675538);
    pub const KEYC_SECONDCLICK11_CONTROL8: Self = Self(42949675794);
    pub const KEYC_SECONDCLICK_CONTROL9: Self = Self(42949672979);
    pub const KEYC_SECONDCLICK1_CONTROL9: Self = Self(42949673235);
    pub const KEYC_SECONDCLICK2_CONTROL9: Self = Self(42949673491);
    pub const KEYC_SECONDCLICK3_CONTROL9: Self = Self(42949673747);
    pub const KEYC_SECONDCLICK6_CONTROL9: Self = Self(42949674515);
    pub const KEYC_SECONDCLICK7_CONTROL9: Self = Self(42949674771);
    pub const KEYC_SECONDCLICK8_CONTROL9: Self = Self(42949675027);
    pub const KEYC_SECONDCLICK9_CONTROL9: Self = Self(42949675283);
    pub const KEYC_SECONDCLICK10_CONTROL9: Self = Self(42949675539);
    pub const KEYC_SECONDCLICK11_CONTROL9: Self = Self(42949675795);
    pub const KEYC_DOUBLECLICK_PANE: Self = Self(47244640256);
    pub const KEYC_DOUBLECLICK1_PANE: Self = Self(47244640512);
    pub const KEYC_DOUBLECLICK2_PANE: Self = Self(47244640768);
    pub const KEYC_DOUBLECLICK3_PANE: Self = Self(47244641024);
    pub const KEYC_DOUBLECLICK6_PANE: Self = Self(47244641792);
    pub const KEYC_DOUBLECLICK7_PANE: Self = Self(47244642048);
    pub const KEYC_DOUBLECLICK8_PANE: Self = Self(47244642304);
    pub const KEYC_DOUBLECLICK9_PANE: Self = Self(47244642560);
    pub const KEYC_DOUBLECLICK10_PANE: Self = Self(47244642816);
    pub const KEYC_DOUBLECLICK11_PANE: Self = Self(47244643072);
    pub const KEYC_DOUBLECLICK_STATUS: Self = Self(47244640257);
    pub const KEYC_DOUBLECLICK1_STATUS: Self = Self(47244640513);
    pub const KEYC_DOUBLECLICK2_STATUS: Self = Self(47244640769);
    pub const KEYC_DOUBLECLICK3_STATUS: Self = Self(47244641025);
    pub const KEYC_DOUBLECLICK6_STATUS: Self = Self(47244641793);
    pub const KEYC_DOUBLECLICK7_STATUS: Self = Self(47244642049);
    pub const KEYC_DOUBLECLICK8_STATUS: Self = Self(47244642305);
    pub const KEYC_DOUBLECLICK9_STATUS: Self = Self(47244642561);
    pub const KEYC_DOUBLECLICK10_STATUS: Self = Self(47244642817);
    pub const KEYC_DOUBLECLICK11_STATUS: Self = Self(47244643073);
    pub const KEYC_DOUBLECLICK_STATUS_LEFT: Self = Self(47244640258);
    pub const KEYC_DOUBLECLICK1_STATUS_LEFT: Self = Self(47244640514);
    pub const KEYC_DOUBLECLICK2_STATUS_LEFT: Self = Self(47244640770);
    pub const KEYC_DOUBLECLICK3_STATUS_LEFT: Self = Self(47244641026);
    pub const KEYC_DOUBLECLICK6_STATUS_LEFT: Self = Self(47244641794);
    pub const KEYC_DOUBLECLICK7_STATUS_LEFT: Self = Self(47244642050);
    pub const KEYC_DOUBLECLICK8_STATUS_LEFT: Self = Self(47244642306);
    pub const KEYC_DOUBLECLICK9_STATUS_LEFT: Self = Self(47244642562);
    pub const KEYC_DOUBLECLICK10_STATUS_LEFT: Self = Self(47244642818);
    pub const KEYC_DOUBLECLICK11_STATUS_LEFT: Self = Self(47244643074);
    pub const KEYC_DOUBLECLICK_STATUS_RIGHT: Self = Self(47244640259);
    pub const KEYC_DOUBLECLICK1_STATUS_RIGHT: Self = Self(47244640515);
    pub const KEYC_DOUBLECLICK2_STATUS_RIGHT: Self = Self(47244640771);
    pub const KEYC_DOUBLECLICK3_STATUS_RIGHT: Self = Self(47244641027);
    pub const KEYC_DOUBLECLICK6_STATUS_RIGHT: Self = Self(47244641795);
    pub const KEYC_DOUBLECLICK7_STATUS_RIGHT: Self = Self(47244642051);
    pub const KEYC_DOUBLECLICK8_STATUS_RIGHT: Self = Self(47244642307);
    pub const KEYC_DOUBLECLICK9_STATUS_RIGHT: Self = Self(47244642563);
    pub const KEYC_DOUBLECLICK10_STATUS_RIGHT: Self = Self(47244642819);
    pub const KEYC_DOUBLECLICK11_STATUS_RIGHT: Self = Self(47244643075);
    pub const KEYC_DOUBLECLICK_STATUS_DEFAULT: Self = Self(47244640260);
    pub const KEYC_DOUBLECLICK1_STATUS_DEFAULT: Self = Self(47244640516);
    pub const KEYC_DOUBLECLICK2_STATUS_DEFAULT: Self = Self(47244640772);
    pub const KEYC_DOUBLECLICK3_STATUS_DEFAULT: Self = Self(47244641028);
    pub const KEYC_DOUBLECLICK6_STATUS_DEFAULT: Self = Self(47244641796);
    pub const KEYC_DOUBLECLICK7_STATUS_DEFAULT: Self = Self(47244642052);
    pub const KEYC_DOUBLECLICK8_STATUS_DEFAULT: Self = Self(47244642308);
    pub const KEYC_DOUBLECLICK9_STATUS_DEFAULT: Self = Self(47244642564);
    pub const KEYC_DOUBLECLICK10_STATUS_DEFAULT: Self = Self(47244642820);
    pub const KEYC_DOUBLECLICK11_STATUS_DEFAULT: Self = Self(47244643076);
    pub const KEYC_DOUBLECLICK_BORDER: Self = Self(47244640261);
    pub const KEYC_DOUBLECLICK1_BORDER: Self = Self(47244640517);
    pub const KEYC_DOUBLECLICK2_BORDER: Self = Self(47244640773);
    pub const KEYC_DOUBLECLICK3_BORDER: Self = Self(47244641029);
    pub const KEYC_DOUBLECLICK6_BORDER: Self = Self(47244641797);
    pub const KEYC_DOUBLECLICK7_BORDER: Self = Self(47244642053);
    pub const KEYC_DOUBLECLICK8_BORDER: Self = Self(47244642309);
    pub const KEYC_DOUBLECLICK9_BORDER: Self = Self(47244642565);
    pub const KEYC_DOUBLECLICK10_BORDER: Self = Self(47244642821);
    pub const KEYC_DOUBLECLICK11_BORDER: Self = Self(47244643077);
    pub const KEYC_DOUBLECLICK_SCROLLBAR_UP: Self = Self(47244640262);
    pub const KEYC_DOUBLECLICK1_SCROLLBAR_UP: Self = Self(47244640518);
    pub const KEYC_DOUBLECLICK2_SCROLLBAR_UP: Self = Self(47244640774);
    pub const KEYC_DOUBLECLICK3_SCROLLBAR_UP: Self = Self(47244641030);
    pub const KEYC_DOUBLECLICK6_SCROLLBAR_UP: Self = Self(47244641798);
    pub const KEYC_DOUBLECLICK7_SCROLLBAR_UP: Self = Self(47244642054);
    pub const KEYC_DOUBLECLICK8_SCROLLBAR_UP: Self = Self(47244642310);
    pub const KEYC_DOUBLECLICK9_SCROLLBAR_UP: Self = Self(47244642566);
    pub const KEYC_DOUBLECLICK10_SCROLLBAR_UP: Self = Self(47244642822);
    pub const KEYC_DOUBLECLICK11_SCROLLBAR_UP: Self = Self(47244643078);
    pub const KEYC_DOUBLECLICK_SCROLLBAR_SLIDER: Self = Self(47244640263);
    pub const KEYC_DOUBLECLICK1_SCROLLBAR_SLIDER: Self = Self(47244640519);
    pub const KEYC_DOUBLECLICK2_SCROLLBAR_SLIDER: Self = Self(47244640775);
    pub const KEYC_DOUBLECLICK3_SCROLLBAR_SLIDER: Self = Self(47244641031);
    pub const KEYC_DOUBLECLICK6_SCROLLBAR_SLIDER: Self = Self(47244641799);
    pub const KEYC_DOUBLECLICK7_SCROLLBAR_SLIDER: Self = Self(47244642055);
    pub const KEYC_DOUBLECLICK8_SCROLLBAR_SLIDER: Self = Self(47244642311);
    pub const KEYC_DOUBLECLICK9_SCROLLBAR_SLIDER: Self = Self(47244642567);
    pub const KEYC_DOUBLECLICK10_SCROLLBAR_SLIDER: Self = Self(47244642823);
    pub const KEYC_DOUBLECLICK11_SCROLLBAR_SLIDER: Self = Self(47244643079);
    pub const KEYC_DOUBLECLICK_SCROLLBAR_DOWN: Self = Self(47244640264);
    pub const KEYC_DOUBLECLICK1_SCROLLBAR_DOWN: Self = Self(47244640520);
    pub const KEYC_DOUBLECLICK2_SCROLLBAR_DOWN: Self = Self(47244640776);
    pub const KEYC_DOUBLECLICK3_SCROLLBAR_DOWN: Self = Self(47244641032);
    pub const KEYC_DOUBLECLICK6_SCROLLBAR_DOWN: Self = Self(47244641800);
    pub const KEYC_DOUBLECLICK7_SCROLLBAR_DOWN: Self = Self(47244642056);
    pub const KEYC_DOUBLECLICK8_SCROLLBAR_DOWN: Self = Self(47244642312);
    pub const KEYC_DOUBLECLICK9_SCROLLBAR_DOWN: Self = Self(47244642568);
    pub const KEYC_DOUBLECLICK10_SCROLLBAR_DOWN: Self = Self(47244642824);
    pub const KEYC_DOUBLECLICK11_SCROLLBAR_DOWN: Self = Self(47244643080);
    pub const KEYC_DOUBLECLICK_EMPTY: Self = Self(47244640265);
    pub const KEYC_DOUBLECLICK1_EMPTY: Self = Self(47244640521);
    pub const KEYC_DOUBLECLICK2_EMPTY: Self = Self(47244640777);
    pub const KEYC_DOUBLECLICK3_EMPTY: Self = Self(47244641033);
    pub const KEYC_DOUBLECLICK6_EMPTY: Self = Self(47244641801);
    pub const KEYC_DOUBLECLICK7_EMPTY: Self = Self(47244642057);
    pub const KEYC_DOUBLECLICK8_EMPTY: Self = Self(47244642313);
    pub const KEYC_DOUBLECLICK9_EMPTY: Self = Self(47244642569);
    pub const KEYC_DOUBLECLICK10_EMPTY: Self = Self(47244642825);
    pub const KEYC_DOUBLECLICK11_EMPTY: Self = Self(47244643081);
    pub const KEYC_DOUBLECLICK_CONTROL0: Self = Self(47244640266);
    pub const KEYC_DOUBLECLICK1_CONTROL0: Self = Self(47244640522);
    pub const KEYC_DOUBLECLICK2_CONTROL0: Self = Self(47244640778);
    pub const KEYC_DOUBLECLICK3_CONTROL0: Self = Self(47244641034);
    pub const KEYC_DOUBLECLICK6_CONTROL0: Self = Self(47244641802);
    pub const KEYC_DOUBLECLICK7_CONTROL0: Self = Self(47244642058);
    pub const KEYC_DOUBLECLICK8_CONTROL0: Self = Self(47244642314);
    pub const KEYC_DOUBLECLICK9_CONTROL0: Self = Self(47244642570);
    pub const KEYC_DOUBLECLICK10_CONTROL0: Self = Self(47244642826);
    pub const KEYC_DOUBLECLICK11_CONTROL0: Self = Self(47244643082);
    pub const KEYC_DOUBLECLICK_CONTROL1: Self = Self(47244640267);
    pub const KEYC_DOUBLECLICK1_CONTROL1: Self = Self(47244640523);
    pub const KEYC_DOUBLECLICK2_CONTROL1: Self = Self(47244640779);
    pub const KEYC_DOUBLECLICK3_CONTROL1: Self = Self(47244641035);
    pub const KEYC_DOUBLECLICK6_CONTROL1: Self = Self(47244641803);
    pub const KEYC_DOUBLECLICK7_CONTROL1: Self = Self(47244642059);
    pub const KEYC_DOUBLECLICK8_CONTROL1: Self = Self(47244642315);
    pub const KEYC_DOUBLECLICK9_CONTROL1: Self = Self(47244642571);
    pub const KEYC_DOUBLECLICK10_CONTROL1: Self = Self(47244642827);
    pub const KEYC_DOUBLECLICK11_CONTROL1: Self = Self(47244643083);
    pub const KEYC_DOUBLECLICK_CONTROL2: Self = Self(47244640268);
    pub const KEYC_DOUBLECLICK1_CONTROL2: Self = Self(47244640524);
    pub const KEYC_DOUBLECLICK2_CONTROL2: Self = Self(47244640780);
    pub const KEYC_DOUBLECLICK3_CONTROL2: Self = Self(47244641036);
    pub const KEYC_DOUBLECLICK6_CONTROL2: Self = Self(47244641804);
    pub const KEYC_DOUBLECLICK7_CONTROL2: Self = Self(47244642060);
    pub const KEYC_DOUBLECLICK8_CONTROL2: Self = Self(47244642316);
    pub const KEYC_DOUBLECLICK9_CONTROL2: Self = Self(47244642572);
    pub const KEYC_DOUBLECLICK10_CONTROL2: Self = Self(47244642828);
    pub const KEYC_DOUBLECLICK11_CONTROL2: Self = Self(47244643084);
    pub const KEYC_DOUBLECLICK_CONTROL3: Self = Self(47244640269);
    pub const KEYC_DOUBLECLICK1_CONTROL3: Self = Self(47244640525);
    pub const KEYC_DOUBLECLICK2_CONTROL3: Self = Self(47244640781);
    pub const KEYC_DOUBLECLICK3_CONTROL3: Self = Self(47244641037);
    pub const KEYC_DOUBLECLICK6_CONTROL3: Self = Self(47244641805);
    pub const KEYC_DOUBLECLICK7_CONTROL3: Self = Self(47244642061);
    pub const KEYC_DOUBLECLICK8_CONTROL3: Self = Self(47244642317);
    pub const KEYC_DOUBLECLICK9_CONTROL3: Self = Self(47244642573);
    pub const KEYC_DOUBLECLICK10_CONTROL3: Self = Self(47244642829);
    pub const KEYC_DOUBLECLICK11_CONTROL3: Self = Self(47244643085);
    pub const KEYC_DOUBLECLICK_CONTROL4: Self = Self(47244640270);
    pub const KEYC_DOUBLECLICK1_CONTROL4: Self = Self(47244640526);
    pub const KEYC_DOUBLECLICK2_CONTROL4: Self = Self(47244640782);
    pub const KEYC_DOUBLECLICK3_CONTROL4: Self = Self(47244641038);
    pub const KEYC_DOUBLECLICK6_CONTROL4: Self = Self(47244641806);
    pub const KEYC_DOUBLECLICK7_CONTROL4: Self = Self(47244642062);
    pub const KEYC_DOUBLECLICK8_CONTROL4: Self = Self(47244642318);
    pub const KEYC_DOUBLECLICK9_CONTROL4: Self = Self(47244642574);
    pub const KEYC_DOUBLECLICK10_CONTROL4: Self = Self(47244642830);
    pub const KEYC_DOUBLECLICK11_CONTROL4: Self = Self(47244643086);
    pub const KEYC_DOUBLECLICK_CONTROL5: Self = Self(47244640271);
    pub const KEYC_DOUBLECLICK1_CONTROL5: Self = Self(47244640527);
    pub const KEYC_DOUBLECLICK2_CONTROL5: Self = Self(47244640783);
    pub const KEYC_DOUBLECLICK3_CONTROL5: Self = Self(47244641039);
    pub const KEYC_DOUBLECLICK6_CONTROL5: Self = Self(47244641807);
    pub const KEYC_DOUBLECLICK7_CONTROL5: Self = Self(47244642063);
    pub const KEYC_DOUBLECLICK8_CONTROL5: Self = Self(47244642319);
    pub const KEYC_DOUBLECLICK9_CONTROL5: Self = Self(47244642575);
    pub const KEYC_DOUBLECLICK10_CONTROL5: Self = Self(47244642831);
    pub const KEYC_DOUBLECLICK11_CONTROL5: Self = Self(47244643087);
    pub const KEYC_DOUBLECLICK_CONTROL6: Self = Self(47244640272);
    pub const KEYC_DOUBLECLICK1_CONTROL6: Self = Self(47244640528);
    pub const KEYC_DOUBLECLICK2_CONTROL6: Self = Self(47244640784);
    pub const KEYC_DOUBLECLICK3_CONTROL6: Self = Self(47244641040);
    pub const KEYC_DOUBLECLICK6_CONTROL6: Self = Self(47244641808);
    pub const KEYC_DOUBLECLICK7_CONTROL6: Self = Self(47244642064);
    pub const KEYC_DOUBLECLICK8_CONTROL6: Self = Self(47244642320);
    pub const KEYC_DOUBLECLICK9_CONTROL6: Self = Self(47244642576);
    pub const KEYC_DOUBLECLICK10_CONTROL6: Self = Self(47244642832);
    pub const KEYC_DOUBLECLICK11_CONTROL6: Self = Self(47244643088);
    pub const KEYC_DOUBLECLICK_CONTROL7: Self = Self(47244640273);
    pub const KEYC_DOUBLECLICK1_CONTROL7: Self = Self(47244640529);
    pub const KEYC_DOUBLECLICK2_CONTROL7: Self = Self(47244640785);
    pub const KEYC_DOUBLECLICK3_CONTROL7: Self = Self(47244641041);
    pub const KEYC_DOUBLECLICK6_CONTROL7: Self = Self(47244641809);
    pub const KEYC_DOUBLECLICK7_CONTROL7: Self = Self(47244642065);
    pub const KEYC_DOUBLECLICK8_CONTROL7: Self = Self(47244642321);
    pub const KEYC_DOUBLECLICK9_CONTROL7: Self = Self(47244642577);
    pub const KEYC_DOUBLECLICK10_CONTROL7: Self = Self(47244642833);
    pub const KEYC_DOUBLECLICK11_CONTROL7: Self = Self(47244643089);
    pub const KEYC_DOUBLECLICK_CONTROL8: Self = Self(47244640274);
    pub const KEYC_DOUBLECLICK1_CONTROL8: Self = Self(47244640530);
    pub const KEYC_DOUBLECLICK2_CONTROL8: Self = Self(47244640786);
    pub const KEYC_DOUBLECLICK3_CONTROL8: Self = Self(47244641042);
    pub const KEYC_DOUBLECLICK6_CONTROL8: Self = Self(47244641810);
    pub const KEYC_DOUBLECLICK7_CONTROL8: Self = Self(47244642066);
    pub const KEYC_DOUBLECLICK8_CONTROL8: Self = Self(47244642322);
    pub const KEYC_DOUBLECLICK9_CONTROL8: Self = Self(47244642578);
    pub const KEYC_DOUBLECLICK10_CONTROL8: Self = Self(47244642834);
    pub const KEYC_DOUBLECLICK11_CONTROL8: Self = Self(47244643090);
    pub const KEYC_DOUBLECLICK_CONTROL9: Self = Self(47244640275);
    pub const KEYC_DOUBLECLICK1_CONTROL9: Self = Self(47244640531);
    pub const KEYC_DOUBLECLICK2_CONTROL9: Self = Self(47244640787);
    pub const KEYC_DOUBLECLICK3_CONTROL9: Self = Self(47244641043);
    pub const KEYC_DOUBLECLICK6_CONTROL9: Self = Self(47244641811);
    pub const KEYC_DOUBLECLICK7_CONTROL9: Self = Self(47244642067);
    pub const KEYC_DOUBLECLICK8_CONTROL9: Self = Self(47244642323);
    pub const KEYC_DOUBLECLICK9_CONTROL9: Self = Self(47244642579);
    pub const KEYC_DOUBLECLICK10_CONTROL9: Self = Self(47244642835);
    pub const KEYC_DOUBLECLICK11_CONTROL9: Self = Self(47244643091);
    pub const KEYC_TRIPLECLICK_PANE: Self = Self(51539607552);
    pub const KEYC_TRIPLECLICK1_PANE: Self = Self(51539607808);
    pub const KEYC_TRIPLECLICK2_PANE: Self = Self(51539608064);
    pub const KEYC_TRIPLECLICK3_PANE: Self = Self(51539608320);
    pub const KEYC_TRIPLECLICK6_PANE: Self = Self(51539609088);
    pub const KEYC_TRIPLECLICK7_PANE: Self = Self(51539609344);
    pub const KEYC_TRIPLECLICK8_PANE: Self = Self(51539609600);
    pub const KEYC_TRIPLECLICK9_PANE: Self = Self(51539609856);
    pub const KEYC_TRIPLECLICK10_PANE: Self = Self(51539610112);
    pub const KEYC_TRIPLECLICK11_PANE: Self = Self(51539610368);
    pub const KEYC_TRIPLECLICK_STATUS: Self = Self(51539607553);
    pub const KEYC_TRIPLECLICK1_STATUS: Self = Self(51539607809);
    pub const KEYC_TRIPLECLICK2_STATUS: Self = Self(51539608065);
    pub const KEYC_TRIPLECLICK3_STATUS: Self = Self(51539608321);
    pub const KEYC_TRIPLECLICK6_STATUS: Self = Self(51539609089);
    pub const KEYC_TRIPLECLICK7_STATUS: Self = Self(51539609345);
    pub const KEYC_TRIPLECLICK8_STATUS: Self = Self(51539609601);
    pub const KEYC_TRIPLECLICK9_STATUS: Self = Self(51539609857);
    pub const KEYC_TRIPLECLICK10_STATUS: Self = Self(51539610113);
    pub const KEYC_TRIPLECLICK11_STATUS: Self = Self(51539610369);
    pub const KEYC_TRIPLECLICK_STATUS_LEFT: Self = Self(51539607554);
    pub const KEYC_TRIPLECLICK1_STATUS_LEFT: Self = Self(51539607810);
    pub const KEYC_TRIPLECLICK2_STATUS_LEFT: Self = Self(51539608066);
    pub const KEYC_TRIPLECLICK3_STATUS_LEFT: Self = Self(51539608322);
    pub const KEYC_TRIPLECLICK6_STATUS_LEFT: Self = Self(51539609090);
    pub const KEYC_TRIPLECLICK7_STATUS_LEFT: Self = Self(51539609346);
    pub const KEYC_TRIPLECLICK8_STATUS_LEFT: Self = Self(51539609602);
    pub const KEYC_TRIPLECLICK9_STATUS_LEFT: Self = Self(51539609858);
    pub const KEYC_TRIPLECLICK10_STATUS_LEFT: Self = Self(51539610114);
    pub const KEYC_TRIPLECLICK11_STATUS_LEFT: Self = Self(51539610370);
    pub const KEYC_TRIPLECLICK_STATUS_RIGHT: Self = Self(51539607555);
    pub const KEYC_TRIPLECLICK1_STATUS_RIGHT: Self = Self(51539607811);
    pub const KEYC_TRIPLECLICK2_STATUS_RIGHT: Self = Self(51539608067);
    pub const KEYC_TRIPLECLICK3_STATUS_RIGHT: Self = Self(51539608323);
    pub const KEYC_TRIPLECLICK6_STATUS_RIGHT: Self = Self(51539609091);
    pub const KEYC_TRIPLECLICK7_STATUS_RIGHT: Self = Self(51539609347);
    pub const KEYC_TRIPLECLICK8_STATUS_RIGHT: Self = Self(51539609603);
    pub const KEYC_TRIPLECLICK9_STATUS_RIGHT: Self = Self(51539609859);
    pub const KEYC_TRIPLECLICK10_STATUS_RIGHT: Self = Self(51539610115);
    pub const KEYC_TRIPLECLICK11_STATUS_RIGHT: Self = Self(51539610371);
    pub const KEYC_TRIPLECLICK_STATUS_DEFAULT: Self = Self(51539607556);
    pub const KEYC_TRIPLECLICK1_STATUS_DEFAULT: Self = Self(51539607812);
    pub const KEYC_TRIPLECLICK2_STATUS_DEFAULT: Self = Self(51539608068);
    pub const KEYC_TRIPLECLICK3_STATUS_DEFAULT: Self = Self(51539608324);
    pub const KEYC_TRIPLECLICK6_STATUS_DEFAULT: Self = Self(51539609092);
    pub const KEYC_TRIPLECLICK7_STATUS_DEFAULT: Self = Self(51539609348);
    pub const KEYC_TRIPLECLICK8_STATUS_DEFAULT: Self = Self(51539609604);
    pub const KEYC_TRIPLECLICK9_STATUS_DEFAULT: Self = Self(51539609860);
    pub const KEYC_TRIPLECLICK10_STATUS_DEFAULT: Self = Self(51539610116);
    pub const KEYC_TRIPLECLICK11_STATUS_DEFAULT: Self = Self(51539610372);
    pub const KEYC_TRIPLECLICK_BORDER: Self = Self(51539607557);
    pub const KEYC_TRIPLECLICK1_BORDER: Self = Self(51539607813);
    pub const KEYC_TRIPLECLICK2_BORDER: Self = Self(51539608069);
    pub const KEYC_TRIPLECLICK3_BORDER: Self = Self(51539608325);
    pub const KEYC_TRIPLECLICK6_BORDER: Self = Self(51539609093);
    pub const KEYC_TRIPLECLICK7_BORDER: Self = Self(51539609349);
    pub const KEYC_TRIPLECLICK8_BORDER: Self = Self(51539609605);
    pub const KEYC_TRIPLECLICK9_BORDER: Self = Self(51539609861);
    pub const KEYC_TRIPLECLICK10_BORDER: Self = Self(51539610117);
    pub const KEYC_TRIPLECLICK11_BORDER: Self = Self(51539610373);
    pub const KEYC_TRIPLECLICK_SCROLLBAR_UP: Self = Self(51539607558);
    pub const KEYC_TRIPLECLICK1_SCROLLBAR_UP: Self = Self(51539607814);
    pub const KEYC_TRIPLECLICK2_SCROLLBAR_UP: Self = Self(51539608070);
    pub const KEYC_TRIPLECLICK3_SCROLLBAR_UP: Self = Self(51539608326);
    pub const KEYC_TRIPLECLICK6_SCROLLBAR_UP: Self = Self(51539609094);
    pub const KEYC_TRIPLECLICK7_SCROLLBAR_UP: Self = Self(51539609350);
    pub const KEYC_TRIPLECLICK8_SCROLLBAR_UP: Self = Self(51539609606);
    pub const KEYC_TRIPLECLICK9_SCROLLBAR_UP: Self = Self(51539609862);
    pub const KEYC_TRIPLECLICK10_SCROLLBAR_UP: Self = Self(51539610118);
    pub const KEYC_TRIPLECLICK11_SCROLLBAR_UP: Self = Self(51539610374);
    pub const KEYC_TRIPLECLICK_SCROLLBAR_SLIDER: Self = Self(51539607559);
    pub const KEYC_TRIPLECLICK1_SCROLLBAR_SLIDER: Self = Self(51539607815);
    pub const KEYC_TRIPLECLICK2_SCROLLBAR_SLIDER: Self = Self(51539608071);
    pub const KEYC_TRIPLECLICK3_SCROLLBAR_SLIDER: Self = Self(51539608327);
    pub const KEYC_TRIPLECLICK6_SCROLLBAR_SLIDER: Self = Self(51539609095);
    pub const KEYC_TRIPLECLICK7_SCROLLBAR_SLIDER: Self = Self(51539609351);
    pub const KEYC_TRIPLECLICK8_SCROLLBAR_SLIDER: Self = Self(51539609607);
    pub const KEYC_TRIPLECLICK9_SCROLLBAR_SLIDER: Self = Self(51539609863);
    pub const KEYC_TRIPLECLICK10_SCROLLBAR_SLIDER: Self = Self(51539610119);
    pub const KEYC_TRIPLECLICK11_SCROLLBAR_SLIDER: Self = Self(51539610375);
    pub const KEYC_TRIPLECLICK_SCROLLBAR_DOWN: Self = Self(51539607560);
    pub const KEYC_TRIPLECLICK1_SCROLLBAR_DOWN: Self = Self(51539607816);
    pub const KEYC_TRIPLECLICK2_SCROLLBAR_DOWN: Self = Self(51539608072);
    pub const KEYC_TRIPLECLICK3_SCROLLBAR_DOWN: Self = Self(51539608328);
    pub const KEYC_TRIPLECLICK6_SCROLLBAR_DOWN: Self = Self(51539609096);
    pub const KEYC_TRIPLECLICK7_SCROLLBAR_DOWN: Self = Self(51539609352);
    pub const KEYC_TRIPLECLICK8_SCROLLBAR_DOWN: Self = Self(51539609608);
    pub const KEYC_TRIPLECLICK9_SCROLLBAR_DOWN: Self = Self(51539609864);
    pub const KEYC_TRIPLECLICK10_SCROLLBAR_DOWN: Self = Self(51539610120);
    pub const KEYC_TRIPLECLICK11_SCROLLBAR_DOWN: Self = Self(51539610376);
    pub const KEYC_TRIPLECLICK_EMPTY: Self = Self(51539607561);
    pub const KEYC_TRIPLECLICK1_EMPTY: Self = Self(51539607817);
    pub const KEYC_TRIPLECLICK2_EMPTY: Self = Self(51539608073);
    pub const KEYC_TRIPLECLICK3_EMPTY: Self = Self(51539608329);
    pub const KEYC_TRIPLECLICK6_EMPTY: Self = Self(51539609097);
    pub const KEYC_TRIPLECLICK7_EMPTY: Self = Self(51539609353);
    pub const KEYC_TRIPLECLICK8_EMPTY: Self = Self(51539609609);
    pub const KEYC_TRIPLECLICK9_EMPTY: Self = Self(51539609865);
    pub const KEYC_TRIPLECLICK10_EMPTY: Self = Self(51539610121);
    pub const KEYC_TRIPLECLICK11_EMPTY: Self = Self(51539610377);
    pub const KEYC_TRIPLECLICK_CONTROL0: Self = Self(51539607562);
    pub const KEYC_TRIPLECLICK1_CONTROL0: Self = Self(51539607818);
    pub const KEYC_TRIPLECLICK2_CONTROL0: Self = Self(51539608074);
    pub const KEYC_TRIPLECLICK3_CONTROL0: Self = Self(51539608330);
    pub const KEYC_TRIPLECLICK6_CONTROL0: Self = Self(51539609098);
    pub const KEYC_TRIPLECLICK7_CONTROL0: Self = Self(51539609354);
    pub const KEYC_TRIPLECLICK8_CONTROL0: Self = Self(51539609610);
    pub const KEYC_TRIPLECLICK9_CONTROL0: Self = Self(51539609866);
    pub const KEYC_TRIPLECLICK10_CONTROL0: Self = Self(51539610122);
    pub const KEYC_TRIPLECLICK11_CONTROL0: Self = Self(51539610378);
    pub const KEYC_TRIPLECLICK_CONTROL1: Self = Self(51539607563);
    pub const KEYC_TRIPLECLICK1_CONTROL1: Self = Self(51539607819);
    pub const KEYC_TRIPLECLICK2_CONTROL1: Self = Self(51539608075);
    pub const KEYC_TRIPLECLICK3_CONTROL1: Self = Self(51539608331);
    pub const KEYC_TRIPLECLICK6_CONTROL1: Self = Self(51539609099);
    pub const KEYC_TRIPLECLICK7_CONTROL1: Self = Self(51539609355);
    pub const KEYC_TRIPLECLICK8_CONTROL1: Self = Self(51539609611);
    pub const KEYC_TRIPLECLICK9_CONTROL1: Self = Self(51539609867);
    pub const KEYC_TRIPLECLICK10_CONTROL1: Self = Self(51539610123);
    pub const KEYC_TRIPLECLICK11_CONTROL1: Self = Self(51539610379);
    pub const KEYC_TRIPLECLICK_CONTROL2: Self = Self(51539607564);
    pub const KEYC_TRIPLECLICK1_CONTROL2: Self = Self(51539607820);
    pub const KEYC_TRIPLECLICK2_CONTROL2: Self = Self(51539608076);
    pub const KEYC_TRIPLECLICK3_CONTROL2: Self = Self(51539608332);
    pub const KEYC_TRIPLECLICK6_CONTROL2: Self = Self(51539609100);
    pub const KEYC_TRIPLECLICK7_CONTROL2: Self = Self(51539609356);
    pub const KEYC_TRIPLECLICK8_CONTROL2: Self = Self(51539609612);
    pub const KEYC_TRIPLECLICK9_CONTROL2: Self = Self(51539609868);
    pub const KEYC_TRIPLECLICK10_CONTROL2: Self = Self(51539610124);
    pub const KEYC_TRIPLECLICK11_CONTROL2: Self = Self(51539610380);
    pub const KEYC_TRIPLECLICK_CONTROL3: Self = Self(51539607565);
    pub const KEYC_TRIPLECLICK1_CONTROL3: Self = Self(51539607821);
    pub const KEYC_TRIPLECLICK2_CONTROL3: Self = Self(51539608077);
    pub const KEYC_TRIPLECLICK3_CONTROL3: Self = Self(51539608333);
    pub const KEYC_TRIPLECLICK6_CONTROL3: Self = Self(51539609101);
    pub const KEYC_TRIPLECLICK7_CONTROL3: Self = Self(51539609357);
    pub const KEYC_TRIPLECLICK8_CONTROL3: Self = Self(51539609613);
    pub const KEYC_TRIPLECLICK9_CONTROL3: Self = Self(51539609869);
    pub const KEYC_TRIPLECLICK10_CONTROL3: Self = Self(51539610125);
    pub const KEYC_TRIPLECLICK11_CONTROL3: Self = Self(51539610381);
    pub const KEYC_TRIPLECLICK_CONTROL4: Self = Self(51539607566);
    pub const KEYC_TRIPLECLICK1_CONTROL4: Self = Self(51539607822);
    pub const KEYC_TRIPLECLICK2_CONTROL4: Self = Self(51539608078);
    pub const KEYC_TRIPLECLICK3_CONTROL4: Self = Self(51539608334);
    pub const KEYC_TRIPLECLICK6_CONTROL4: Self = Self(51539609102);
    pub const KEYC_TRIPLECLICK7_CONTROL4: Self = Self(51539609358);
    pub const KEYC_TRIPLECLICK8_CONTROL4: Self = Self(51539609614);
    pub const KEYC_TRIPLECLICK9_CONTROL4: Self = Self(51539609870);
    pub const KEYC_TRIPLECLICK10_CONTROL4: Self = Self(51539610126);
    pub const KEYC_TRIPLECLICK11_CONTROL4: Self = Self(51539610382);
    pub const KEYC_TRIPLECLICK_CONTROL5: Self = Self(51539607567);
    pub const KEYC_TRIPLECLICK1_CONTROL5: Self = Self(51539607823);
    pub const KEYC_TRIPLECLICK2_CONTROL5: Self = Self(51539608079);
    pub const KEYC_TRIPLECLICK3_CONTROL5: Self = Self(51539608335);
    pub const KEYC_TRIPLECLICK6_CONTROL5: Self = Self(51539609103);
    pub const KEYC_TRIPLECLICK7_CONTROL5: Self = Self(51539609359);
    pub const KEYC_TRIPLECLICK8_CONTROL5: Self = Self(51539609615);
    pub const KEYC_TRIPLECLICK9_CONTROL5: Self = Self(51539609871);
    pub const KEYC_TRIPLECLICK10_CONTROL5: Self = Self(51539610127);
    pub const KEYC_TRIPLECLICK11_CONTROL5: Self = Self(51539610383);
    pub const KEYC_TRIPLECLICK_CONTROL6: Self = Self(51539607568);
    pub const KEYC_TRIPLECLICK1_CONTROL6: Self = Self(51539607824);
    pub const KEYC_TRIPLECLICK2_CONTROL6: Self = Self(51539608080);
    pub const KEYC_TRIPLECLICK3_CONTROL6: Self = Self(51539608336);
    pub const KEYC_TRIPLECLICK6_CONTROL6: Self = Self(51539609104);
    pub const KEYC_TRIPLECLICK7_CONTROL6: Self = Self(51539609360);
    pub const KEYC_TRIPLECLICK8_CONTROL6: Self = Self(51539609616);
    pub const KEYC_TRIPLECLICK9_CONTROL6: Self = Self(51539609872);
    pub const KEYC_TRIPLECLICK10_CONTROL6: Self = Self(51539610128);
    pub const KEYC_TRIPLECLICK11_CONTROL6: Self = Self(51539610384);
    pub const KEYC_TRIPLECLICK_CONTROL7: Self = Self(51539607569);
    pub const KEYC_TRIPLECLICK1_CONTROL7: Self = Self(51539607825);
    pub const KEYC_TRIPLECLICK2_CONTROL7: Self = Self(51539608081);
    pub const KEYC_TRIPLECLICK3_CONTROL7: Self = Self(51539608337);
    pub const KEYC_TRIPLECLICK6_CONTROL7: Self = Self(51539609105);
    pub const KEYC_TRIPLECLICK7_CONTROL7: Self = Self(51539609361);
    pub const KEYC_TRIPLECLICK8_CONTROL7: Self = Self(51539609617);
    pub const KEYC_TRIPLECLICK9_CONTROL7: Self = Self(51539609873);
    pub const KEYC_TRIPLECLICK10_CONTROL7: Self = Self(51539610129);
    pub const KEYC_TRIPLECLICK11_CONTROL7: Self = Self(51539610385);
    pub const KEYC_TRIPLECLICK_CONTROL8: Self = Self(51539607570);
    pub const KEYC_TRIPLECLICK1_CONTROL8: Self = Self(51539607826);
    pub const KEYC_TRIPLECLICK2_CONTROL8: Self = Self(51539608082);
    pub const KEYC_TRIPLECLICK3_CONTROL8: Self = Self(51539608338);
    pub const KEYC_TRIPLECLICK6_CONTROL8: Self = Self(51539609106);
    pub const KEYC_TRIPLECLICK7_CONTROL8: Self = Self(51539609362);
    pub const KEYC_TRIPLECLICK8_CONTROL8: Self = Self(51539609618);
    pub const KEYC_TRIPLECLICK9_CONTROL8: Self = Self(51539609874);
    pub const KEYC_TRIPLECLICK10_CONTROL8: Self = Self(51539610130);
    pub const KEYC_TRIPLECLICK11_CONTROL8: Self = Self(51539610386);
    pub const KEYC_TRIPLECLICK_CONTROL9: Self = Self(51539607571);
    pub const KEYC_TRIPLECLICK1_CONTROL9: Self = Self(51539607827);
    pub const KEYC_TRIPLECLICK2_CONTROL9: Self = Self(51539608083);
    pub const KEYC_TRIPLECLICK3_CONTROL9: Self = Self(51539608339);
    pub const KEYC_TRIPLECLICK6_CONTROL9: Self = Self(51539609107);
    pub const KEYC_TRIPLECLICK7_CONTROL9: Self = Self(51539609363);
    pub const KEYC_TRIPLECLICK8_CONTROL9: Self = Self(51539609619);
    pub const KEYC_TRIPLECLICK9_CONTROL9: Self = Self(51539609875);
    pub const KEYC_TRIPLECLICK10_CONTROL9: Self = Self(51539610131);
    pub const KEYC_TRIPLECLICK11_CONTROL9: Self = Self(51539610387);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct utf8_state(pub ::core::ffi::c_uint);
impl utf8_state {
    pub const UTF8_MORE: Self = Self(0);
    pub const UTF8_DONE: Self = Self(1);
    pub const UTF8_ERROR: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct prompt_create_data {
    pub fs: *mut cmd_find_state,
    pub prompt: *const ::core::ffi::c_char,
    pub input: *const ::core::ffi::c_char,
    pub r#type: prompt_type,
    pub flags: ::core::ffi::c_int,
    pub style: grid_cell,
    pub command_style: grid_cell,
    pub style_str: *const ::core::ffi::c_char,
    pub command_style_str: *const ::core::ffi::c_char,
    pub cstyle: screen_cursor_style,
    pub command_cstyle: screen_cursor_style,
    pub ccolour: ::core::ffi::c_int,
    pub command_ccolour: ::core::ffi::c_int,
    pub cmode: ::core::ffi::c_int,
    pub command_cmode: ::core::ffi::c_int,
    pub message_format: *const ::core::ffi::c_char,
    pub keys: ::core::ffi::c_int,
    pub word_separators: *const ::core::ffi::c_char,
    pub inputcb: prompt_input_cb,
    pub freecb: prompt_free_cb,
    pub data: *mut ::core::ffi::c_void,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct prompt_draw_data {
    pub ctx: *mut screen_write_ctx,
    pub cursor_x: *mut u_int,
    pub area_x: u_int,
    pub area_width: u_int,
    pub prompt_line: u_int,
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
#[derive(Copy, Clone)]
#[repr(C)]
pub struct paste_buffer {
    pub data: *mut ::core::ffi::c_char,
    pub size: size_t,
    pub name: *mut ::core::ffi::c_char,
    pub created: time_t,
    pub automatic: ::core::ffi::c_int,
    pub order: u_int,
    pub name_entry: C2Rust_Unnamed_40,
    pub time_entry: C2Rust_Unnamed_39,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_39 {
    pub rbe_left: *mut paste_buffer,
    pub rbe_right: *mut paste_buffer,
    pub rbe_parent: *mut paste_buffer,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_40 {
    pub rbe_left: *mut paste_buffer,
    pub rbe_right: *mut paste_buffer,
    pub rbe_parent: *mut paste_buffer,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct prompt_layout {
    pub area_x: u_int,
    pub area_width: u_int,
    pub content_x: u_int,
    pub content_width: u_int,
    pub label_width: u_int,
    pub input_x: u_int,
    pub cursor_x: u_int,
    pub input_offset: u_int,
    pub input_width: u_int,
}
pub use crate::src::platform::libc_bindings::NULL;
pub const KEYC_META: ::core::ffi::c_ulonglong = 0x100000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_CTRL: ::core::ffi::c_ulonglong = 0x200000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_VI: ::core::ffi::c_ulonglong = 0x20000000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_MODIFIERS: ::core::ffi::c_ulonglong = 0xff0000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_FLAGS: ::core::ffi::c_ulonglong = 0xff000000000000
    as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff
    as ::core::ffi::c_ulonglong;
pub const MODEKEY_VI: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const PROMPT_NTYPES: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const PROMPT_SINGLE: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PROMPT_NUMERIC: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const PROMPT_INCREMENTAL: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const PROMPT_NOFORMAT: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PROMPT_KEY: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const PROMPT_ACCEPT: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const PROMPT_QUOTENEXT: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const PROMPT_BSPACE_EXIT: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const PROMPT_NOFREEZE: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const PROMPT_COMMANDMODE: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const PROMPT_ISPANE: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const PROMPT_ISMODE: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const PROMPT_EDITARROWS: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
unsafe extern "C" fn prompt_flags_to_string(
    mut flags: ::core::ffi::c_int,
) -> *const ::core::ffi::c_char {
    static mut tmp: [::core::ffi::c_char; 256] = [0; 256];
    *(&raw mut tmp as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    if flags & PROMPT_SINGLE != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"SINGLE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_NUMERIC != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"NUMERIC,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_INCREMENTAL != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"INCREMENTAL,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_NOFORMAT != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"NOFORMAT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_KEY != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"KEY,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_ACCEPT != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"ACCEPT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_QUOTENEXT != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"QUOTENEXT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_BSPACE_EXIT != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"BSPACE_EXIT,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_NOFREEZE != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"NOFREEZE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_COMMANDMODE != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"COMMANDMODE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_ISPANE != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"ISPANE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_ISMODE != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"ISMODE,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if flags & PROMPT_EDITARROWS != 0 {
        strlcat(
            &raw mut tmp as *mut ::core::ffi::c_char,
            b"EDITARROWS,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if *(&raw mut tmp as *mut ::core::ffi::c_char) as ::core::ffi::c_int
        != '\0' as ::core::ffi::c_int
    {
        tmp[strlen(&raw mut tmp as *mut ::core::ffi::c_char)
            .wrapping_sub(1 as size_t)] = '\0' as ::core::ffi::c_char;
    }
    return &raw mut tmp as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_set_options(
    mut pd: *mut prompt_create_data,
    mut s: *mut session,
) {
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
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
    let mut n: u_int = 0;
    if !s.is_null() {
        oo = (*s).options;
    } else {
        oo = global_s_options;
    }
    style_apply(
        &raw mut (*pd).style,
        oo,
        b"message-style\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    style_apply(
        &raw mut (*pd).command_style,
        oo,
        b"message-command-style\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    (*pd).style_str = options_get_string(
        oo,
        b"message-style\0".as_ptr() as *const ::core::ffi::c_char,
    );
    (*pd).command_style_str = options_get_string(
        oo,
        b"message-command-style\0".as_ptr() as *const ::core::ffi::c_char,
    );
    n = options_get_number(
        oo,
        b"prompt-cursor-style\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    screen_set_cursor_style(n, &raw mut (*pd).cstyle, &raw mut (*pd).cmode);
    n = options_get_number(
        oo,
        b"prompt-command-cursor-style\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    screen_set_cursor_style(
        n,
        &raw mut (*pd).command_cstyle,
        &raw mut (*pd).command_cmode,
    );
    style_apply(
        &raw mut gc,
        oo,
        b"prompt-cursor-colour\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    (*pd).ccolour = gc.fg;
    style_apply(
        &raw mut gc,
        oo,
        b"prompt-command-cursor-colour\0".as_ptr() as *const ::core::ffi::c_char,
        ::core::ptr::null_mut::<format_tree>(),
    );
    (*pd).command_ccolour = gc.fg;
    (*pd).message_format = options_get_string(
        oo,
        b"message-format\0".as_ptr() as *const ::core::ffi::c_char,
    );
    (*pd).keys = options_get_number(
        oo,
        b"status-keys\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    (*pd).word_separators = options_get_string(
        oo,
        b"word-separators\0".as_ptr() as *const ::core::ffi::c_char,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_create(
    mut pd: *const prompt_create_data,
) -> *mut prompt {
    let mut pr: *mut prompt = ::core::ptr::null_mut::<prompt>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut input: *const ::core::ffi::c_char = (*pd).input;
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    pr = xcalloc(1 as size_t, ::core::mem::size_of::<prompt>()) as *mut prompt;
    if !(*pd).fs.is_null() {
        ft = format_create_from_state(
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            (*pd).fs,
        );
        cmd_find_copy_state(&raw mut (*pr).state, (*pd).fs);
    } else {
        ft = format_create_defaults(
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null_mut::<session>(),
            ::core::ptr::null_mut::<winlink>(),
            ::core::ptr::null_mut::<window_pane>(),
        );
        cmd_find_clear_state(&raw mut (*pr).state, 0 as ::core::ffi::c_int);
    }
    if input.is_null() {
        input = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    (*pr).string = xstrdup((*pd).prompt);
    if (*pd).flags & PROMPT_NOFORMAT != 0 {
        tmp = xstrdup(input);
    } else {
        tmp = format_expand_time(ft, input);
    }
    if (*pd).flags & PROMPT_INCREMENTAL != 0 {
        (*pr).last = xstrdup(tmp);
        (*pr).buffer = utf8_fromcstr(b"\0".as_ptr() as *const ::core::ffi::c_char);
    } else {
        (*pr).last = ::core::ptr::null_mut::<::core::ffi::c_char>();
        (*pr).buffer = utf8_fromcstr(tmp);
    }
    (*pr).index = utf8_strlen((*pr).buffer);
    free(tmp as *mut ::core::ffi::c_void);
    (*pr).inputcb = (*pd).inputcb;
    (*pr).freecb = (*pd).freecb;
    (*pr).data = (*pd).data;
    (*pr).flags = (*pd).flags;
    (*pr).r#type = (*pd).r#type;
    memcpy(
        &raw mut (*pr).style as *mut ::core::ffi::c_void,
        &raw const (*pd).style as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    memcpy(
        &raw mut (*pr).command_style as *mut ::core::ffi::c_void,
        &raw const (*pd).command_style as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    (*pr).style_str = xstrdup((*pd).style_str);
    (*pr).command_style_str = xstrdup((*pd).command_style_str);
    (*pr).cstyle = (*pd).cstyle;
    (*pr).command_cstyle = (*pd).command_cstyle;
    (*pr).ccolour = (*pd).ccolour;
    (*pr).command_ccolour = (*pd).command_ccolour;
    (*pr).cmode = (*pd).cmode;
    (*pr).command_cmode = (*pd).command_cmode;
    (*pr).message_format = xstrdup((*pd).message_format);
    (*pr).keys = (*pd).keys;
    (*pr).word_separators = xstrdup((*pd).word_separators);
    format_free(ft);
    return pr;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_free(mut pr: *mut prompt) {
    if !pr.is_null() {
        if (*pr).freecb.is_some() && !(*pr).data.is_null() {
            (*pr).freecb.expect("non-null function pointer")((*pr).data);
        }
        free((*pr).message_format as *mut ::core::ffi::c_void);
        free((*pr).style_str as *mut ::core::ffi::c_void);
        free((*pr).command_style_str as *mut ::core::ffi::c_void);
        free((*pr).word_separators as *mut ::core::ffi::c_void);
        free((*pr).last as *mut ::core::ffi::c_void);
        free((*pr).string as *mut ::core::ffi::c_void);
        free((*pr).buffer as *mut ::core::ffi::c_void);
        free((*pr).copied as *mut ::core::ffi::c_void);
        prompt_clear_complete(pr);
        free(pr as *mut ::core::ffi::c_void);
    }
}
unsafe extern "C" fn prompt_fire_callback(
    mut pr: *mut prompt,
    mut s: *const ::core::ffi::c_char,
    mut r#type: prompt_key_result,
    mut redraw: *mut ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut result: prompt_result = prompt_result::PROMPT_CONTINUE;
    result = (*pr).inputcb.expect("non-null function pointer")((*pr).data, s, r#type);
    if result.0 == prompt_result::PROMPT_CLOSE.0 {
        (*pr).closed = 1 as ::core::ffi::c_int;
        return 1 as ::core::ffi::c_int;
    }
    if !redraw.is_null() {
        *redraw = 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_incremental_start(mut pr: *mut prompt) {
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if (*pr).flags & PROMPT_INCREMENTAL != 0 {
        tmp = utf8_tocstr((*pr).buffer);
        xasprintf(&raw mut cp, b"=%s\0".as_ptr() as *const ::core::ffi::c_char, tmp);
        prompt_fire_callback(
            pr,
            cp,
            prompt_key_result::PROMPT_KEY_HANDLED,
            ::core::ptr::null_mut::<::core::ffi::c_int>(),
        );
        free(cp as *mut ::core::ffi::c_void);
        free(tmp as *mut ::core::ffi::c_void);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_update(
    mut pr: *mut prompt,
    mut msg: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
) {
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if cmd_find_valid_state(&raw mut (*pr).state) != 0 {
        ft = format_create_from_state(
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            &raw mut (*pr).state,
        );
    } else {
        ft = format_create_defaults(
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null_mut::<session>(),
            ::core::ptr::null_mut::<winlink>(),
            ::core::ptr::null_mut::<window_pane>(),
        );
    }
    free((*pr).string as *mut ::core::ffi::c_void);
    (*pr).string = xstrdup(msg);
    if input.is_null() {
        input = b"\0".as_ptr() as *const ::core::ffi::c_char;
    }
    free((*pr).buffer as *mut ::core::ffi::c_void);
    if (*pr).flags & PROMPT_NOFORMAT != 0 {
        tmp = xstrdup(input);
    } else {
        tmp = format_expand_time(ft, input);
    }
    (*pr).buffer = utf8_fromcstr(tmp);
    (*pr).index = utf8_strlen((*pr).buffer);
    free(tmp as *mut ::core::ffi::c_void);
    memset(
        &raw mut (*pr).hindex as *mut u_int as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<[u_int; 2]>(),
    );
    (*pr).closed = 0 as ::core::ffi::c_int;
    prompt_clear_complete(pr);
    format_free(ft);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_closed(mut pr: *mut prompt) -> ::core::ffi::c_int {
    return (*pr).closed;
}
unsafe extern "C" fn prompt_redraw_character(
    mut ctx: *mut screen_write_ctx,
    mut offset: u_int,
    mut pwidth: u_int,
    mut width: *mut u_int,
    mut gc: *mut grid_cell,
    mut ud: *const utf8_data,
) -> ::core::ffi::c_int {
    let mut ch: u_char = 0;
    if *width < offset {
        *width = (*width).wrapping_add((*ud).width as u_int);
        return 1 as ::core::ffi::c_int;
    }
    if *width >= offset.wrapping_add(pwidth) {
        return 0 as ::core::ffi::c_int;
    }
    *width = (*width).wrapping_add((*ud).width as u_int);
    if *width > offset.wrapping_add(pwidth) {
        return 0 as ::core::ffi::c_int;
    }
    ch = *(&raw const (*ud).data as *const u_char);
    if (*ud).size as ::core::ffi::c_int == 1 as ::core::ffi::c_int
        && (ch as ::core::ffi::c_int <= 0x1f as ::core::ffi::c_int
            || ch as ::core::ffi::c_int == 0x7f as ::core::ffi::c_int)
    {
        (*gc).data.data[0usize] = '^' as u_char;
        (*gc).data.data[1usize] = (if ch as ::core::ffi::c_int
            == 0x7f as ::core::ffi::c_int
        {
            '?' as ::core::ffi::c_int
        } else {
            ch as ::core::ffi::c_int | 0x40 as ::core::ffi::c_int
        }) as u_char;
        (*gc).data.have = 2 as u_char;
        (*gc).data.size = (*gc).data.have;
        (*gc).data.width = 2 as u_char;
    } else {
        utf8_copy(&raw mut (*gc).data, ud);
    }
    screen_write_cell(ctx, gc);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_redraw_quote(
    mut pr: *const prompt,
    mut pcursor: u_int,
    mut input_x: u_int,
    mut ctx: *mut screen_write_ctx,
    mut offset: u_int,
    mut pw: u_int,
    mut w: *mut u_int,
    mut gc: *mut grid_cell,
) -> ::core::ffi::c_int {
    let mut ud: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    if (*pr).flags & PROMPT_QUOTENEXT != 0 && pcursor >= offset
        && (*(*ctx).s).cx == input_x.wrapping_add(pcursor).wrapping_sub(offset)
    {
        utf8_set(&raw mut ud, '^' as u_char);
        return prompt_redraw_character(ctx, offset, pw, w, gc, &raw mut ud);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_draw_complete(
    mut pr: *mut prompt,
    mut ctx: *mut screen_write_ctx,
    mut ax: u_int,
    mut aw: u_int,
    mut cx: u_int,
    mut py: u_int,
    mut base: *const grid_cell,
) {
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
    let mut ud: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
    let mut avail: u_int = 0;
    let mut width: u_int = 0;
    let mut i: u_int = 0;
    if (*pr).complete_display.is_null() {
        return;
    }
    if (*pr).index != utf8_strlen((*pr).buffer) {
        return;
    }
    if cx < ax || cx.wrapping_sub(ax) >= aw {
        return;
    }
    avail = aw.wrapping_sub(cx.wrapping_sub(ax));
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        base as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    gc.attr = (gc.attr as ::core::ffi::c_int | GRID_ATTR_UNDERSCORE) as u_short;
    screen_write_cursormove(
        ctx,
        cx as ::core::ffi::c_int,
        py as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    width = 0 as u_int;
    ud = utf8_fromcstr((*pr).complete_display);
    i = 0 as u_int;
    while (*ud.offset(i as isize)).size as ::core::ffi::c_int != 0 as ::core::ffi::c_int
    {
        if width.wrapping_add((*ud.offset(i as isize)).width as u_int) > avail {
            break;
        }
        utf8_copy(&raw mut gc.data, ud.offset(i as isize));
        screen_write_cell(ctx, &raw mut gc);
        width = width.wrapping_add((*ud.offset(i as isize)).width as u_int);
        i = i.wrapping_add(1);
    }
    free(ud as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn prompt_format_tree(mut pr: *mut prompt) -> *mut format_tree {
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if cmd_find_valid_state(&raw mut (*pr).state) != 0 {
        ft = format_create_from_state(
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            &raw mut (*pr).state,
        );
    } else {
        ft = format_create_defaults(
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null_mut::<session>(),
            ::core::ptr::null_mut::<winlink>(),
            ::core::ptr::null_mut::<window_pane>(),
        );
    }
    tmp = utf8_tocstr((*pr).buffer);
    format_add(
        ft,
        b"prompt_input\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        tmp,
    );
    free(tmp as *mut ::core::ffi::c_void);
    format_add(
        ft,
        b"prompt_flags\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        prompt_flags_to_string((*pr).flags),
    );
    format_add(
        ft,
        b"prompt_type\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        prompt_type_string((*pr).r#type),
    );
    if (*pr).flags & PROMPT_COMMANDMODE != 0 {
        format_add(
            ft,
            b"command_prompt\0".as_ptr() as *const ::core::ffi::c_char,
            b"1\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        format_add(
            ft,
            b"command_prompt\0".as_ptr() as *const ::core::ffi::c_char,
            b"0\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    return ft;
}
unsafe extern "C" fn prompt_expand1(
    mut pr: *mut prompt,
    mut ft: *mut format_tree,
) -> *mut ::core::ffi::c_char {
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut prompt: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    prompt = format_expand_time(ft, (*pr).string);
    format_add(
        ft,
        b"message\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        prompt,
    );
    expanded = format_expand_time(ft, (*pr).message_format);
    free(prompt as *mut ::core::ffi::c_void);
    return expanded;
}
unsafe extern "C" fn prompt_effective_style(
    mut pr: *mut prompt,
    mut sy: *mut style,
    mut ft: *mut format_tree,
) {
    let mut s: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut gc: *mut grid_cell = ::core::ptr::null_mut::<grid_cell>();
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if (*pr).flags & PROMPT_COMMANDMODE != 0 {
        s = (*pr).command_style_str;
        gc = &raw mut (*pr).command_style;
    } else {
        s = (*pr).style_str;
        gc = &raw mut (*pr).style;
    }
    style_set(sy, gc);
    if !s.is_null() {
        expanded = format_expand_time(ft, s);
        if style_parse(sy, &raw const grid_default_cell, expanded)
            != 0 as ::core::ffi::c_int
        {
            style_set(sy, gc);
        }
        free(expanded as *mut ::core::ffi::c_void);
    }
}
unsafe extern "C" fn prompt_layout(
    mut pr: *mut prompt,
    mut ax: u_int,
    mut aw: u_int,
    mut pl: *mut prompt_layout,
    mut expanded: *mut *mut ::core::ffi::c_char,
    mut sy: *mut style,
) {
    let mut local: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut pcursor: u_int = 0;
    let mut pwidth: u_int = 0;
    let mut end: u_int = 0;
    let mut width: u_int = 0;
    let mut offset: u_int = 0;
    let mut avail: u_int = 0;
    memset(
        pl as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<prompt_layout>(),
    );
    (*pl).area_x = ax;
    (*pl).area_width = aw;
    ft = prompt_format_tree(pr);
    if !sy.is_null() {
        prompt_effective_style(pr, sy, ft);
    }
    if !expanded.is_null() {
        *expanded = prompt_expand1(pr, ft);
    } else {
        local = prompt_expand1(pr, ft);
        expanded = &raw mut local;
    }
    format_free(ft);
    if aw == 0 as u_int {
        free(local as *mut ::core::ffi::c_void);
        return;
    }
    (*pl).label_width = format_width(*expanded);
    if (*pl).label_width > aw {
        (*pl).label_width = aw;
    }
    pcursor = utf8_strwidth((*pr).buffer, (*pr).index as ssize_t);
    pwidth = utf8_strwidth((*pr).buffer, -1 as ssize_t);
    if (*pr).flags & PROMPT_QUOTENEXT != 0 {
        pwidth = pwidth.wrapping_add(1);
    }
    avail = aw.wrapping_sub((*pl).label_width);
    if avail == 0 as u_int {
        (*pl).input_offset = 0 as u_int;
        (*pl).input_width = 0 as u_int;
        (*pl).cursor_x = (*pl).label_width;
    } else {
        if pcursor >= avail {
            offset = pcursor.wrapping_sub(avail).wrapping_add(1 as u_int);
            width = avail;
        } else {
            offset = 0 as u_int;
            width = pwidth;
        }
        if width > avail {
            width = avail;
        }
        (*pl).input_offset = offset;
        (*pl).input_width = width;
        (*pl).cursor_x = (*pl).label_width.wrapping_add(pcursor).wrapping_sub(offset);
    }
    (*pl).content_width = (*pl).label_width.wrapping_add((*pl).input_width);
    if !(*pr).complete_display.is_null() && (*pr).index == utf8_strlen((*pr).buffer)
        && (*pl).cursor_x < aw
    {
        avail = aw.wrapping_sub((*pl).cursor_x);
        width = utf8_cstrwidth((*pr).complete_display);
        if width > avail {
            width = avail;
        }
        end = (*pl).cursor_x.wrapping_add(width);
        if end > (*pl).content_width {
            (*pl).content_width = end;
        }
    }
    if (*pl).content_width > aw {
        (*pl).content_width = aw;
    }
    if !sy.is_null() {
        match (*sy).align {
            style_align::STYLE_ALIGN_CENTRE
            | style_align::STYLE_ALIGN_ABSOLUTE_CENTRE => {
                (*pl).content_x = ax
                    .wrapping_add(
                        aw.wrapping_sub((*pl).content_width).wrapping_div(2 as u_int),
                    );
            }
            style_align::STYLE_ALIGN_RIGHT => {
                (*pl).content_x = ax.wrapping_add(aw).wrapping_sub((*pl).content_width);
            }
            _ => {
                (*pl).content_x = ax;
            }
        }
    } else {
        (*pl).content_x = ax;
    }
    (*pl).input_x = (*pl).content_x.wrapping_add((*pl).label_width);
    (*pl).cursor_x = (*pl).cursor_x.wrapping_add((*pl).content_x);
    free(local as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn prompt_mouse_complete(
    mut pr: *mut prompt,
    mut x: u_int,
    mut cx: u_int,
    mut ax: u_int,
    mut aw: u_int,
    mut redraw: *mut ::core::ffi::c_int,
) -> prompt_key_result {
    let mut replace: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut avail: u_int = 0;
    let mut clicked: u_int = 0;
    let mut end: u_int = 0;
    let mut i: u_int = 0;
    let mut start: u_int = 0;
    let mut width: u_int = 0;
    if (*pr).complete_display.is_null() || (*pr).complete_size == 0 as u_int {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    if (*pr).index != utf8_strlen((*pr).buffer) {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    if cx < ax || cx.wrapping_sub(ax) >= aw || x < cx {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    avail = aw.wrapping_sub(cx.wrapping_sub(ax));
    clicked = x.wrapping_sub(cx);
    width = utf8_cstrwidth((*pr).complete_display);
    if width > avail {
        width = avail;
    }
    if clicked >= width {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    end = 0 as u_int;
    i = 0 as u_int;
    while i < (*pr).complete_size {
        start = end.wrapping_add(1 as u_int);
        end = start
            .wrapping_add(utf8_cstrwidth(*(*pr).complete_list.offset(i as isize)));
        if clicked < start || clicked >= end {
            i = i.wrapping_add(1);
        } else {
            xasprintf(
                &raw mut replace,
                b"%s \0".as_ptr() as *const ::core::ffi::c_char,
                *(*pr).complete_list.offset(i as isize),
            );
            if prompt_replace_complete(pr, replace) != 0 {
                prompt_clear_complete(pr);
                if !redraw.is_null() {
                    *redraw = 1 as ::core::ffi::c_int;
                }
            }
            free(replace as *mut ::core::ffi::c_void);
            return prompt_key_result::PROMPT_KEY_HANDLED;
        }
    }
    return prompt_key_result::PROMPT_KEY_HANDLED;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_draw(
    mut pr: *mut prompt,
    mut pd: *mut prompt_draw_data,
) {
    let mut ctx: *mut screen_write_ctx = (*pd).ctx;
    let mut s: *mut screen = (*ctx).s;
    let mut ax: u_int = (*pd).area_x;
    let mut py: u_int = (*pd).prompt_line;
    let mut cx: *mut u_int = ::core::ptr::null_mut::<u_int>();
    let mut aw: u_int = (*pd).area_width;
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
    let mut pl: prompt_layout = prompt_layout {
        area_x: 0,
        area_width: 0,
        content_x: 0,
        content_width: 0,
        label_width: 0,
        input_x: 0,
        cursor_x: 0,
        input_offset: 0,
        input_width: 0,
    };
    let mut sy: style = style {
        gc: grid_cell {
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
        },
        ignore: 0,
        dim: 0,
        fill: 0,
        align: style_align::STYLE_ALIGN_DEFAULT,
        list: style_list::STYLE_LIST_OFF,
        range_type: style_range_type::STYLE_RANGE_NONE,
        range_argument: 0,
        range_string: [0; 16],
        width: 0,
        width_percentage: 0,
        pad: 0,
        default_type: style_default_type::STYLE_DEFAULT_BASE,
        link: 0,
    };
    let mut i: u_int = 0;
    let mut width: u_int = 0;
    let mut pcursor: u_int = 0;
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if (*pr).flags & PROMPT_COMMANDMODE != 0 {
        (*s).default_cstyle = crate::src::terminal::screen::screen_cursor_style(
            (*pr).command_cstyle.0,
        );
        (*s).default_mode = (*pr).command_cmode;
        (*s).default_ccolour = (*pr).command_ccolour;
    } else {
        (*s).default_cstyle = crate::src::terminal::screen::screen_cursor_style((*pr).cstyle.0);
        (*s).default_mode = (*pr).cmode;
        (*s).default_ccolour = (*pr).ccolour;
    }
    prompt_layout(pr, ax, aw, &raw mut pl, &raw mut expanded, &raw mut sy);
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw mut sy.gc as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    cx = (*pd).cursor_x;
    *cx = pl.cursor_x;
    screen_write_cursormove(
        ctx,
        ax as ::core::ffi::c_int,
        py as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
    if sy.fill != 8 as ::core::ffi::c_int {
        screen_write_clearcharacter(ctx, aw, sy.fill as u_int);
    }
    pcursor = utf8_strwidth((*pr).buffer, (*pr).index as ssize_t);
    if pl.content_width != 0 as u_int {
        screen_write_cursormove(
            ctx,
            pl.content_x as ::core::ffi::c_int,
            py as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        if pl.label_width != 0 as u_int {
            format_draw(
                ctx,
                &raw mut gc,
                pl.label_width,
                expanded,
                ::core::ptr::null_mut::<style_ranges>(),
                0 as ::core::ffi::c_int,
            );
        }
        screen_write_cursormove(
            ctx,
            pl.input_x as ::core::ffi::c_int,
            py as ::core::ffi::c_int,
            0 as ::core::ffi::c_int,
        );
        width = 0 as u_int;
        i = 0 as u_int;
        while (*(*pr).buffer.offset(i as isize)).size as ::core::ffi::c_int
            != 0 as ::core::ffi::c_int
        {
            if prompt_redraw_quote(
                pr,
                pcursor,
                pl.input_x,
                ctx,
                pl.input_offset,
                pl.input_width,
                &raw mut width,
                &raw mut gc,
            ) == 0
            {
                break;
            }
            if prompt_redraw_character(
                ctx,
                pl.input_offset,
                pl.input_width,
                &raw mut width,
                &raw mut gc,
                (*pr).buffer.offset(i as isize),
            ) == 0
            {
                break;
            }
            i = i.wrapping_add(1);
        }
        prompt_redraw_quote(
            pr,
            pcursor,
            pl.input_x,
            ctx,
            pl.input_offset,
            pl.input_width,
            &raw mut width,
            &raw mut gc,
        );
        prompt_draw_complete(
            pr,
            ctx,
            pl.content_x,
            pl.content_width,
            pl.cursor_x,
            py,
            &raw mut gc,
        );
    }
    free(expanded as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_mouse(
    mut pr: *mut prompt,
    mut x: u_int,
    mut ax: u_int,
    mut aw: u_int,
    mut redraw: *mut ::core::ffi::c_int,
) -> prompt_key_result {
    let mut ud: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    let mut pl: prompt_layout = prompt_layout {
        area_x: 0,
        area_width: 0,
        content_x: 0,
        content_width: 0,
        label_width: 0,
        input_x: 0,
        cursor_x: 0,
        input_offset: 0,
        input_width: 0,
    };
    let mut sy: style = style {
        gc: grid_cell {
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
        },
        ignore: 0,
        dim: 0,
        fill: 0,
        align: style_align::STYLE_ALIGN_DEFAULT,
        list: style_list::STYLE_LIST_OFF,
        range_type: style_range_type::STYLE_RANGE_NONE,
        range_argument: 0,
        range_string: [0; 16],
        width: 0,
        width_percentage: 0,
        pad: 0,
        default_type: style_default_type::STYLE_DEFAULT_BASE,
        link: 0,
    };
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut pwidth: u_int = 0;
    let mut width: u_int = 0;
    let mut target: u_int = 0;
    let mut idx: size_t = 0;
    if x < ax || x >= ax.wrapping_add(aw) {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    prompt_layout(pr, ax, aw, &raw mut pl, &raw mut expanded, &raw mut sy);
    free(expanded as *mut ::core::ffi::c_void);
    if pl.input_width == 0 as u_int {
        return prompt_key_result::PROMPT_KEY_HANDLED;
    }
    pwidth = utf8_strwidth((*pr).buffer, -1 as ssize_t);
    if (*pr).flags & PROMPT_QUOTENEXT != 0 {
        pwidth = pwidth.wrapping_add(1);
    }
    result = prompt_mouse_complete(
        pr,
        x,
        pl.cursor_x,
        pl.content_x,
        pl.content_width,
        redraw,
    );
    if result.0 != prompt_key_result::PROMPT_KEY_NOT_HANDLED.0 {
        return result;
    }
    if x <= pl.input_x {
        target = pl.input_offset;
    } else {
        target = pl.input_offset.wrapping_add(x).wrapping_sub(pl.input_x);
    }
    if target > pwidth {
        target = pwidth;
    }
    width = 0 as u_int;
    idx = 0 as size_t;
    while (*(*pr).buffer.offset(idx as isize)).size as ::core::ffi::c_int
        != 0 as ::core::ffi::c_int
    {
        ud = (*pr).buffer.offset(idx as isize);
        if width >= target {
            break;
        }
        width = width.wrapping_add((*ud).width as u_int);
        idx = idx.wrapping_add(1);
    }
    if idx == (*pr).index {
        return prompt_key_result::PROMPT_KEY_HANDLED;
    }
    (*pr).index = idx;
    prompt_clear_complete(pr);
    if !redraw.is_null() {
        *redraw = 1 as ::core::ffi::c_int;
    }
    return prompt_key_result::PROMPT_KEY_HANDLED;
}
unsafe extern "C" fn prompt_in_list(
    mut ws: *const ::core::ffi::c_char,
    mut ud: *const utf8_data,
) -> ::core::ffi::c_int {
    if (*ud).size as ::core::ffi::c_int != 1 as ::core::ffi::c_int
        || (*ud).width as ::core::ffi::c_int != 1 as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    return !(strchr(ws, *(&raw const (*ud).data as *const u_char) as ::core::ffi::c_int)
        as *const ::core::ffi::c_char)
        .is_null() as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_space(mut ud: *const utf8_data) -> ::core::ffi::c_int {
    if (*ud).size as ::core::ffi::c_int != 1 as ::core::ffi::c_int
        || (*ud).width as ::core::ffi::c_int != 1 as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    return (*(&raw const (*ud).data as *const u_char) as ::core::ffi::c_int
        == ' ' as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_keypad_key(mut key: key_code) -> key_code {
    if key & KEYC_MASK_MODIFIERS != 0 {
        return key;
    }
    match key {
        8589934623 => return '/' as key_code,
        8589934624 => return '*' as key_code,
        8589934625 => return '-' as key_code,
        8589934626 => return '7' as key_code,
        8589934627 => return '8' as key_code,
        8589934628 => return '9' as key_code,
        8589934629 => return '+' as key_code,
        8589934630 => return '4' as key_code,
        8589934631 => return '5' as key_code,
        8589934632 => return '6' as key_code,
        8589934633 => return '1' as key_code,
        8589934634 => return '2' as key_code,
        8589934635 => return '3' as key_code,
        8589934636 => return '\r' as key_code,
        8589934637 => return '0' as key_code,
        8589934638 => return '.' as key_code,
        _ => {}
    }
    return key;
}
unsafe extern "C" fn prompt_translate_key(
    mut pr: *mut prompt,
    mut key: key_code,
    mut new_key: *mut key_code,
    mut redraw: *mut ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    if !(*pr).flags & PROMPT_COMMANDMODE != 0 {
        match key {
            35184372088929 | 35184372088931 | 35184372088933 | 35184372088935
            | 35184372088936 | 9 | 35184372088939 | 35184372088942 | 35184372088944
            | 35184372088948 | 35184372088949 | 35184372088950 | 35184372088951
            | 35184372088953 | 10 | 13 | 35192962023453 | 35192962023454 | 8589934599
            | 8589934613 | 8589934620 | 8589934615 | 8589934614 | 8589934621 | 8589934622
            | 8589934619 => {
                *new_key = key;
                return 1 as ::core::ffi::c_int;
            }
            27 | 35184372088923 => {
                (*pr).flags |= PROMPT_COMMANDMODE;
                if (*pr).index != 0 as size_t {
                    (*pr).index = (*pr).index.wrapping_sub(1);
                }
                *redraw = 1 as ::core::ffi::c_int;
                return 0 as ::core::ffi::c_int;
            }
            _ => {}
        }
        *new_key = key;
        return 2 as ::core::ffi::c_int;
    }
    match key {
        8589934599 => {
            *new_key = C2Rust_Unnamed_38::KEYC_LEFT.0 as key_code;
            return 1 as ::core::ffi::c_int;
        }
        65 | 73 | 67 | 115 | 97 => {
            (*pr).flags &= !PROMPT_COMMANDMODE;
            *redraw = 1 as ::core::ffi::c_int;
        }
        83 => {
            (*pr).flags &= !PROMPT_COMMANDMODE;
            *redraw = 1 as ::core::ffi::c_int;
            *new_key = ('u' as ::core::ffi::c_ulonglong | KEYC_CTRL) as key_code;
            return 1 as ::core::ffi::c_int;
        }
        105 => {
            (*pr).flags &= !PROMPT_COMMANDMODE;
            *redraw = 1 as ::core::ffi::c_int;
            return 0 as ::core::ffi::c_int;
        }
        27 | 35184372088923 => return 0 as ::core::ffi::c_int,
        _ => {}
    }
    match key {
        65 | 36 => {
            *new_key = C2Rust_Unnamed_38::KEYC_END.0 as key_code;
            return 1 as ::core::ffi::c_int;
        }
        73 | 48 | 94 => {
            *new_key = C2Rust_Unnamed_38::KEYC_HOME.0 as key_code;
            return 1 as ::core::ffi::c_int;
        }
        67 | 68 => {
            *new_key = ('k' as ::core::ffi::c_ulonglong | KEYC_CTRL) as key_code;
            return 1 as ::core::ffi::c_int;
        }
        8589934599 | 88 => {
            *new_key = C2Rust_Unnamed_38::KEYC_BSPACE.0 as key_code;
            return 1 as ::core::ffi::c_int;
        }
        98 => {
            *new_key = ('b' as ::core::ffi::c_ulonglong | KEYC_META) as key_code;
            return 1 as ::core::ffi::c_int;
        }
        66 => {
            *new_key = ('B' as ::core::ffi::c_ulonglong | KEYC_VI) as key_code;
            return 1 as ::core::ffi::c_int;
        }
        100 => {
            *new_key = ('u' as ::core::ffi::c_ulonglong | KEYC_CTRL) as key_code;
            return 1 as ::core::ffi::c_int;
        }
        101 => {
            *new_key = ('e' as ::core::ffi::c_ulonglong | KEYC_VI) as key_code;
            return 1 as ::core::ffi::c_int;
        }
        69 => {
            *new_key = ('E' as ::core::ffi::c_ulonglong | KEYC_VI) as key_code;
            return 1 as ::core::ffi::c_int;
        }
        119 => {
            *new_key = ('w' as ::core::ffi::c_ulonglong | KEYC_VI) as key_code;
            return 1 as ::core::ffi::c_int;
        }
        87 => {
            *new_key = ('W' as ::core::ffi::c_ulonglong | KEYC_VI) as key_code;
            return 1 as ::core::ffi::c_int;
        }
        112 => {
            *new_key = ('y' as ::core::ffi::c_ulonglong | KEYC_CTRL) as key_code;
            return 1 as ::core::ffi::c_int;
        }
        113 => {
            *new_key = ('c' as ::core::ffi::c_ulonglong | KEYC_CTRL) as key_code;
            return 1 as ::core::ffi::c_int;
        }
        115 | 8589934613 | 120 => {
            *new_key = C2Rust_Unnamed_38::KEYC_DC.0 as key_code;
            return 1 as ::core::ffi::c_int;
        }
        8589934620 | 106 => {
            *new_key = C2Rust_Unnamed_38::KEYC_DOWN.0 as key_code;
            return 1 as ::core::ffi::c_int;
        }
        8589934621 | 104 => {
            *new_key = C2Rust_Unnamed_38::KEYC_LEFT.0 as key_code;
            return 1 as ::core::ffi::c_int;
        }
        97 | 8589934622 | 108 => {
            *new_key = C2Rust_Unnamed_38::KEYC_RIGHT.0 as key_code;
            return 1 as ::core::ffi::c_int;
        }
        8589934619 | 107 => {
            *new_key = C2Rust_Unnamed_38::KEYC_UP.0 as key_code;
            return 1 as ::core::ffi::c_int;
        }
        35184372088936 | 35184372088931 | 10 | 13 => return 1 as ::core::ffi::c_int,
        _ => {}
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_paste(mut pr: *mut prompt) -> ::core::ffi::c_int {
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut bufdata: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut size: size_t = 0;
    let mut n: size_t = 0;
    let mut bufsize: size_t = 0;
    let mut i: u_int = 0;
    let mut ud: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
    let mut udp: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
    let mut more: utf8_state = utf8_state::UTF8_MORE;
    size = utf8_strlen((*pr).buffer);
    if !(*pr).copied.is_null() {
        ud = (*pr).copied;
        n = utf8_strlen((*pr).copied);
    } else {
        pb = paste_get_top(::core::ptr::null_mut::<*mut ::core::ffi::c_char>());
        if pb.is_null() {
            return 0 as ::core::ffi::c_int;
        }
        bufdata = paste_buffer_data(pb, &raw mut bufsize);
        udp = xreallocarray(
            NULL,
            bufsize.wrapping_add(1 as size_t),
            ::core::mem::size_of::<utf8_data>(),
        ) as *mut utf8_data;
        ud = udp;
        i = 0 as u_int;
        while i as size_t != bufsize {
            more = utf8_open(udp, *bufdata.offset(i as isize) as u_char);
            if more.0 == utf8_state::UTF8_MORE.0 {
                loop {
                    i = i.wrapping_add(1);
                    if !(i as size_t != bufsize && more.0 == utf8_state::UTF8_MORE.0) {
                        break;
                    }
                    more = utf8_append(udp, *bufdata.offset(i as isize) as u_char);
                }
                if more.0 == utf8_state::UTF8_DONE.0 {
                    udp = udp.offset(1);
                    continue;
                } else {
                    i = i.wrapping_sub((*udp).have as u_int);
                }
            }
            if *bufdata.offset(i as isize) as ::core::ffi::c_int
                <= 31 as ::core::ffi::c_int
                || *bufdata.offset(i as isize) as ::core::ffi::c_int
                    >= 127 as ::core::ffi::c_int
            {
                break;
            }
            utf8_set(udp, *bufdata.offset(i as isize) as u_char);
            udp = udp.offset(1);
            i = i.wrapping_add(1);
        }
        (*udp).size = 0 as u_char;
        n = udp.offset_from(ud) as size_t;
    }
    if n != 0 as size_t {
        (*pr).buffer = xreallocarray(
            (*pr).buffer as *mut ::core::ffi::c_void,
            size.wrapping_add(n).wrapping_add(1 as size_t),
            ::core::mem::size_of::<utf8_data>(),
        ) as *mut utf8_data;
        if (*pr).index == size {
            memcpy(
                (*pr).buffer.offset((*pr).index as isize) as *mut ::core::ffi::c_void,
                ud as *const ::core::ffi::c_void,
                n.wrapping_mul(::core::mem::size_of::<utf8_data>()),
            );
            (*pr).index = (*pr).index.wrapping_add(n);
            (*(*pr).buffer.offset((*pr).index as isize)).size = 0 as u_char;
        } else {
            memmove(
                (*pr).buffer.offset((*pr).index as isize).offset(n as isize)
                    as *mut ::core::ffi::c_void,
                (*pr).buffer.offset((*pr).index as isize) as *const ::core::ffi::c_void,
                size
                    .wrapping_add(1 as size_t)
                    .wrapping_sub((*pr).index)
                    .wrapping_mul(::core::mem::size_of::<utf8_data>()),
            );
            memcpy(
                (*pr).buffer.offset((*pr).index as isize) as *mut ::core::ffi::c_void,
                ud as *const ::core::ffi::c_void,
                n.wrapping_mul(::core::mem::size_of::<utf8_data>()),
            );
            (*pr).index = (*pr).index.wrapping_add(n);
        }
    }
    if ud != (*pr).copied {
        free(ud as *mut ::core::ffi::c_void);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_replace_complete(
    mut pr: *mut prompt,
    mut s: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut word: [::core::ffi::c_char; 64] = [0; 64];
    let mut allocated: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut size: size_t = 0;
    let mut n: size_t = 0;
    let mut off: size_t = 0;
    let mut idx: size_t = 0;
    let mut used: size_t = 0;
    let mut first: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
    let mut last: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
    let mut ud: *mut utf8_data = ::core::ptr::null_mut::<utf8_data>();
    idx = (*pr).index;
    if idx != 0 as size_t {
        idx = idx.wrapping_sub(1);
    }
    size = utf8_strlen((*pr).buffer);
    first = (*pr).buffer.offset(idx as isize);
    while first > (*pr).buffer && prompt_space(first) == 0 {
        first = first.offset(-1);
    }
    while (*first).size as ::core::ffi::c_int != 0 as ::core::ffi::c_int
        && prompt_space(first) != 0
    {
        first = first.offset(1);
    }
    last = (*pr).buffer.offset(idx as isize);
    while (*last).size as ::core::ffi::c_int != 0 as ::core::ffi::c_int
        && prompt_space(last) == 0
    {
        last = last.offset(1);
    }
    while last > (*pr).buffer && prompt_space(last) != 0 {
        last = last.offset(-1);
    }
    if (*last).size as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
        last = last.offset(1);
    }
    if last < first {
        return 0 as ::core::ffi::c_int;
    }
    if s.is_null() {
        used = 0 as size_t;
        ud = first;
        while ud < last {
            if used.wrapping_add((*ud).size as size_t)
                >= ::core::mem::size_of::<[::core::ffi::c_char; 64]>()
            {
                break;
            }
            memcpy(
                (&raw mut word as *mut ::core::ffi::c_char).offset(used as isize)
                    as *mut ::core::ffi::c_void,
                &raw mut (*ud).data as *mut u_char as *const ::core::ffi::c_void,
                (*ud).size as size_t,
            );
            used = used.wrapping_add((*ud).size as size_t);
            ud = ud.offset(1);
        }
        if ud != last {
            return 0 as ::core::ffi::c_int;
        }
        word[used] = '\0' as ::core::ffi::c_char;
    }
    if s.is_null() {
        allocated = prompt_complete(
            pr,
            &raw mut word as *mut ::core::ffi::c_char,
            first.offset_from((*pr).buffer) as u_int,
        );
        if allocated.is_null() {
            return 0 as ::core::ffi::c_int;
        }
        s = allocated;
    }
    n = size
        .wrapping_sub(last.offset_from((*pr).buffer) as size_t)
        .wrapping_add(1 as size_t);
    memmove(
        first as *mut ::core::ffi::c_void,
        last as *const ::core::ffi::c_void,
        n.wrapping_mul(::core::mem::size_of::<utf8_data>()),
    );
    size = size.wrapping_sub(last.offset_from(first) as size_t);
    size = size.wrapping_add(strlen(s));
    off = first.offset_from((*pr).buffer) as size_t;
    (*pr).buffer = xreallocarray(
        (*pr).buffer as *mut ::core::ffi::c_void,
        size.wrapping_add(1 as size_t),
        ::core::mem::size_of::<utf8_data>(),
    ) as *mut utf8_data;
    first = (*pr).buffer.offset(off as isize);
    memmove(
        first.offset(strlen(s) as isize) as *mut ::core::ffi::c_void,
        first as *const ::core::ffi::c_void,
        n.wrapping_mul(::core::mem::size_of::<utf8_data>()),
    );
    idx = 0 as size_t;
    while idx < strlen(s) {
        utf8_set(first.offset(idx as isize), *s.offset(idx as isize) as u_char);
        idx = idx.wrapping_add(1);
    }
    (*pr).index = (first.offset_from((*pr).buffer) as size_t).wrapping_add(strlen(s));
    free(allocated as *mut ::core::ffi::c_void);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn prompt_forward_word(
    mut pr: *mut prompt,
    mut size: size_t,
    mut vi: ::core::ffi::c_int,
    mut separators: *const ::core::ffi::c_char,
) {
    let mut idx: size_t = (*pr).index;
    let mut word_is_separators: ::core::ffi::c_int = 0;
    if vi == 0 {
        while idx != size && prompt_space((*pr).buffer.offset(idx as isize)) != 0 {
            idx = idx.wrapping_add(1);
        }
    }
    if idx == size {
        (*pr).index = idx;
        return;
    }
    word_is_separators = (prompt_in_list(separators, (*pr).buffer.offset(idx as isize))
        != 0 && prompt_space((*pr).buffer.offset(idx as isize)) == 0)
        as ::core::ffi::c_int;
    loop {
        idx = idx.wrapping_add(1);
        if prompt_space((*pr).buffer.offset(idx as isize)) != 0 {
            if vi != 0 {
                while idx != size && prompt_space((*pr).buffer.offset(idx as isize)) != 0
                {
                    idx = idx.wrapping_add(1);
                }
            }
            break;
        } else if !(idx != size
            && word_is_separators
                == prompt_in_list(separators, (*pr).buffer.offset(idx as isize)))
        {
            break;
        }
    }
    (*pr).index = idx;
}
unsafe extern "C" fn prompt_end_word(
    mut pr: *mut prompt,
    mut size: size_t,
    mut separators: *const ::core::ffi::c_char,
) {
    let mut idx: size_t = (*pr).index;
    let mut word_is_separators: ::core::ffi::c_int = 0;
    if idx == size {
        return;
    }
    loop {
        idx = idx.wrapping_add(1);
        if idx == size {
            (*pr).index = idx;
            return;
        }
        if prompt_space((*pr).buffer.offset(idx as isize)) == 0 {
            break;
        }
    }
    word_is_separators = prompt_in_list(separators, (*pr).buffer.offset(idx as isize));
    loop {
        idx = idx.wrapping_add(1);
        if idx == size {
            break;
        }
        if !(prompt_space((*pr).buffer.offset(idx as isize)) == 0
            && word_is_separators
                == prompt_in_list(separators, (*pr).buffer.offset(idx as isize)))
        {
            break;
        }
    }
    (*pr).index = idx.wrapping_sub(1 as size_t);
}
unsafe extern "C" fn prompt_backward_word(
    mut pr: *mut prompt,
    mut separators: *const ::core::ffi::c_char,
) {
    let mut idx: size_t = (*pr).index;
    let mut word_is_separators: ::core::ffi::c_int = 0;
    while idx != 0 as size_t {
        idx = idx.wrapping_sub(1);
        if prompt_space((*pr).buffer.offset(idx as isize)) == 0 {
            break;
        }
    }
    word_is_separators = prompt_in_list(separators, (*pr).buffer.offset(idx as isize));
    while idx != 0 as size_t {
        idx = idx.wrapping_sub(1);
        if !(prompt_space((*pr).buffer.offset(idx as isize)) != 0
            || word_is_separators
                != prompt_in_list(separators, (*pr).buffer.offset(idx as isize)))
        {
            continue;
        }
        idx = idx.wrapping_add(1);
        break;
    }
    (*pr).index = idx;
}
unsafe extern "C" fn prompt_done(
    mut pr: *mut prompt,
    mut s: *const ::core::ffi::c_char,
    mut redraw: *mut ::core::ffi::c_int,
) -> prompt_key_result {
    if prompt_fire_callback(pr, s, prompt_key_result::PROMPT_KEY_CLOSE, redraw) != 0 {
        return prompt_key_result::PROMPT_KEY_CLOSE;
    }
    return prompt_key_result::PROMPT_KEY_HANDLED;
}
unsafe extern "C" fn prompt_check_move(
    mut pr: *mut prompt,
    mut key: key_code,
) -> prompt_key_result {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if !(*pr).flags & PROMPT_INCREMENTAL != 0 {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    match key {
        8589934619 | 8589934620 | 8589934617 | 8589934616 => {}
        8589934621 | 8589934622 => {
            if (*pr).flags & PROMPT_EDITARROWS != 0 {
                return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
            }
        }
        _ => return prompt_key_result::PROMPT_KEY_NOT_HANDLED,
    }
    s = utf8_tocstr((*pr).buffer);
    if prompt_fire_callback(
        pr,
        s,
        prompt_key_result::PROMPT_KEY_MOVE,
        ::core::ptr::null_mut::<::core::ffi::c_int>(),
    ) != 0
    {
        free(s as *mut ::core::ffi::c_void);
        return prompt_key_result::PROMPT_KEY_CLOSE;
    }
    free(s as *mut ::core::ffi::c_void);
    return prompt_key_result::PROMPT_KEY_MOVE;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_key(
    mut pr: *mut prompt,
    mut key: key_code,
    mut redraw: *mut ::core::ffi::c_int,
) -> prompt_key_result {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut prefix: ::core::ffi::c_char = '=' as ::core::ffi::c_char;
    let mut histstr: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut ks: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut size: size_t = 0;
    let mut idx: size_t = 0;
    let mut tmp: utf8_data = utf8_data {
        data: [0; 32],
        have: 0,
        size: 0,
        width: 0,
    };
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_HANDLED;
    let mut word_is_separators: ::core::ffi::c_int = 0;
    (*pr).closed = 0 as ::core::ffi::c_int;
    prompt_clear_complete(pr);
    if (*pr).flags & PROMPT_KEY != 0 {
        ks = key_string_lookup_key(key, 0 as ::core::ffi::c_int);
        if prompt_fire_callback(
            pr,
            ks,
            prompt_key_result::PROMPT_KEY_CLOSE,
            ::core::ptr::null_mut::<::core::ffi::c_int>(),
        ) == 0
        {
            (*pr).closed = 1 as ::core::ffi::c_int;
        }
        return prompt_key_result::PROMPT_KEY_CLOSE;
    }
    size = utf8_strlen((*pr).buffer);
    key &= !KEYC_MASK_FLAGS;
    key = prompt_keypad_key(key);
    '_changed: {
        '_append_key: {
            if (*pr).flags & PROMPT_NUMERIC != 0 {
                if !(key >= '0' as key_code && key <= '9' as key_code) {
                    s = utf8_tocstr((*pr).buffer);
                    if prompt_fire_callback(
                        pr,
                        s,
                        prompt_key_result::PROMPT_KEY_CLOSE,
                        ::core::ptr::null_mut::<::core::ffi::c_int>(),
                    ) == 0
                    {
                        (*pr).closed = 1 as ::core::ffi::c_int;
                    }
                    free(s as *mut ::core::ffi::c_void);
                    return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
                }
            } else if (*pr).flags & (PROMPT_SINGLE | PROMPT_QUOTENEXT) != 0 {
                if key & KEYC_MASK_KEY
                    == C2Rust_Unnamed_38::KEYC_BSPACE.0 as ::core::ffi::c_ulonglong
                {
                    key = 0x7f as key_code;
                } else if key & KEYC_MASK_KEY > 0x7f as ::core::ffi::c_ulonglong {
                    if !(key & KEYC_MASK_TYPE
                        == (key_code_type::KEYC_TYPE_UNICODE.0 as ::core::ffi::c_int
                            as ::core::ffi::c_ulonglong) << 32 as ::core::ffi::c_int
                        && key & KEYC_MASK_KEY > 0x7f as ::core::ffi::c_ulonglong)
                    {
                        return prompt_key_result::PROMPT_KEY_HANDLED;
                    }
                    key &= KEYC_MASK_KEY;
                } else {
                    key
                        &= if key & KEYC_CTRL != 0 {
                            0x1f as ::core::ffi::c_ulonglong
                        } else {
                            KEYC_MASK_KEY
                        };
                }
                (*pr).flags &= !PROMPT_QUOTENEXT;
            } else {
                if (*pr).keys == MODEKEY_VI {
                    match prompt_translate_key(pr, key, &raw mut key, redraw) {
                        1 => {}
                        2 => {
                            break '_append_key;
                        }
                        _ => return prompt_key_result::PROMPT_KEY_HANDLED,
                    }
                }
                result = prompt_check_move(pr, key);
                if result.0 != prompt_key_result::PROMPT_KEY_NOT_HANDLED.0 {
                    return result;
                }
                result = prompt_key_result::PROMPT_KEY_HANDLED;
                match key {
                    8589934621 | 35184372088930 => {
                        if (*pr).index > 0 as size_t {
                            (*pr).index = (*pr).index.wrapping_sub(1);
                        }
                    }
                    8589934622 | 35184372088934 => {
                        if (*pr).index < size {
                            (*pr).index = (*pr).index.wrapping_add(1);
                        }
                    }
                    8589934614 | 35184372088929 => {
                        if (*pr).index != 0 as size_t {
                            (*pr).index = 0 as size_t;
                        }
                    }
                    8589934615 | 35184372088933 => {
                        if (*pr).index != size {
                            (*pr).index = size;
                        }
                    }
                    9 => {
                        if prompt_replace_complete(
                            pr,
                            ::core::ptr::null::<::core::ffi::c_char>(),
                        ) != 0
                        {
                            break '_changed;
                        }
                    }
                    8589934599 | 35184372088936 => {
                        if (*pr).flags & PROMPT_BSPACE_EXIT != 0 && size == 0 as size_t {
                            return prompt_done(
                                pr,
                                ::core::ptr::null::<::core::ffi::c_char>(),
                                redraw,
                            );
                        }
                        if (*pr).index != 0 as size_t {
                            if (*pr).index == size {
                                (*pr).index = (*pr).index.wrapping_sub(1);
                                (*(*pr).buffer.offset((*pr).index as isize)).size = 0
                                    as u_char;
                            } else {
                                memmove(
                                    (*pr)
                                        .buffer
                                        .offset((*pr).index as isize)
                                        .offset(-(1 as ::core::ffi::c_int as isize))
                                        as *mut ::core::ffi::c_void,
                                    (*pr).buffer.offset((*pr).index as isize)
                                        as *const ::core::ffi::c_void,
                                    size
                                        .wrapping_add(1 as size_t)
                                        .wrapping_sub((*pr).index)
                                        .wrapping_mul(::core::mem::size_of::<utf8_data>()),
                                );
                                (*pr).index = (*pr).index.wrapping_sub(1);
                            }
                            break '_changed;
                        }
                    }
                    8589934613 | 35184372088932 => {
                        if (*pr).index != size {
                            memmove(
                                (*pr).buffer.offset((*pr).index as isize)
                                    as *mut ::core::ffi::c_void,
                                (*pr)
                                    .buffer
                                    .offset((*pr).index as isize)
                                    .offset(1 as ::core::ffi::c_int as isize)
                                    as *const ::core::ffi::c_void,
                                size
                                    .wrapping_sub((*pr).index)
                                    .wrapping_mul(::core::mem::size_of::<utf8_data>()),
                            );
                            break '_changed;
                        }
                    }
                    35184372088949 => {
                        (*(*pr).buffer.offset(0isize)).size = 0 as u_char;
                        (*pr).index = 0 as size_t;
                        break '_changed;
                    }
                    35184372088939 => {
                        if (*pr).index < size {
                            (*(*pr).buffer.offset((*pr).index as isize)).size = 0
                                as u_char;
                            break '_changed;
                        }
                    }
                    35184372088951 => {
                        idx = (*pr).index;
                        while idx != 0 as size_t {
                            idx = idx.wrapping_sub(1);
                            if prompt_space((*pr).buffer.offset(idx as isize)) == 0 {
                                break;
                            }
                        }
                        word_is_separators = prompt_in_list(
                            (*pr).word_separators,
                            (*pr).buffer.offset(idx as isize),
                        );
                        while idx != 0 as size_t {
                            idx = idx.wrapping_sub(1);
                            if !(prompt_space((*pr).buffer.offset(idx as isize)) != 0
                                || word_is_separators
                                    != prompt_in_list(
                                        (*pr).word_separators,
                                        (*pr).buffer.offset(idx as isize),
                                    ))
                            {
                                continue;
                            }
                            idx = idx.wrapping_add(1);
                            break;
                        }
                        free((*pr).copied as *mut ::core::ffi::c_void);
                        (*pr).copied = xcalloc(
                            ::core::mem::size_of::<utf8_data>(),
                            (*pr).index.wrapping_sub(idx).wrapping_add(1 as size_t),
                        ) as *mut utf8_data;
                        memcpy(
                            (*pr).copied as *mut ::core::ffi::c_void,
                            (*pr).buffer.offset(idx as isize)
                                as *const ::core::ffi::c_void,
                            (*pr)
                                .index
                                .wrapping_sub(idx)
                                .wrapping_mul(::core::mem::size_of::<utf8_data>()),
                        );
                        memmove(
                            (*pr).buffer.offset(idx as isize)
                                as *mut ::core::ffi::c_void,
                            (*pr).buffer.offset((*pr).index as isize)
                                as *const ::core::ffi::c_void,
                            size
                                .wrapping_add(1 as size_t)
                                .wrapping_sub((*pr).index)
                                .wrapping_mul(::core::mem::size_of::<utf8_data>()),
                        );
                        memset(
                            (*pr)
                                .buffer
                                .offset(size as isize)
                                .offset(-((*pr).index.wrapping_sub(idx) as isize))
                                as *mut ::core::ffi::c_void,
                            '\0' as ::core::ffi::c_int,
                            (*pr)
                                .index
                                .wrapping_sub(idx)
                                .wrapping_mul(::core::mem::size_of::<utf8_data>()),
                        );
                        (*pr).index = idx;
                        break '_changed;
                    }
                    35192962023454 | 17592186044518 => {
                        prompt_forward_word(
                            pr,
                            size,
                            0 as ::core::ffi::c_int,
                            (*pr).word_separators,
                        );
                        break '_changed;
                    }
                    9007199254741061 => {
                        prompt_end_word(
                            pr,
                            size,
                            b"\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                        break '_changed;
                    }
                    9007199254741093 => {
                        prompt_end_word(pr, size, (*pr).word_separators);
                        break '_changed;
                    }
                    9007199254741079 => {
                        prompt_forward_word(
                            pr,
                            size,
                            1 as ::core::ffi::c_int,
                            b"\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                        break '_changed;
                    }
                    9007199254741111 => {
                        prompt_forward_word(
                            pr,
                            size,
                            1 as ::core::ffi::c_int,
                            (*pr).word_separators,
                        );
                        break '_changed;
                    }
                    9007199254741058 => {
                        prompt_backward_word(
                            pr,
                            b"\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                        break '_changed;
                    }
                    35192962023453 | 17592186044514 => {
                        prompt_backward_word(pr, (*pr).word_separators);
                        break '_changed;
                    }
                    8589934619 | 35184372088944 => {
                        histstr = prompt_up_history(
                            &raw mut (*pr).hindex as *mut u_int,
                            (*pr).r#type.0,
                        );
                        if !histstr.is_null() {
                            free((*pr).buffer as *mut ::core::ffi::c_void);
                            (*pr).buffer = utf8_fromcstr(histstr);
                            (*pr).index = utf8_strlen((*pr).buffer);
                            break '_changed;
                        }
                    }
                    8589934620 | 35184372088942 => {
                        histstr = prompt_down_history(
                            &raw mut (*pr).hindex as *mut u_int,
                            (*pr).r#type.0,
                        );
                        if !histstr.is_null() {
                            free((*pr).buffer as *mut ::core::ffi::c_void);
                            (*pr).buffer = utf8_fromcstr(histstr);
                            (*pr).index = utf8_strlen((*pr).buffer);
                            break '_changed;
                        }
                    }
                    35184372088953 => {
                        if prompt_paste(pr) != 0 {
                            break '_changed;
                        }
                    }
                    35184372088948 => {
                        idx = (*pr).index;
                        if idx < size {
                            idx = idx.wrapping_add(1);
                        }
                        if idx >= 2 as size_t {
                            utf8_copy(
                                &raw mut tmp,
                                (*pr).buffer.offset(idx.wrapping_sub(2 as size_t) as isize),
                            );
                            utf8_copy(
                                (*pr).buffer.offset(idx.wrapping_sub(2 as size_t) as isize),
                                (*pr).buffer.offset(idx.wrapping_sub(1 as size_t) as isize),
                            );
                            utf8_copy(
                                (*pr).buffer.offset(idx.wrapping_sub(1 as size_t) as isize),
                                &raw mut tmp,
                            );
                            (*pr).index = idx;
                            break '_changed;
                        }
                    }
                    13 | 10 => {
                        s = utf8_tocstr((*pr).buffer);
                        if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                            prompt_add_history(s, (*pr).r#type.0);
                        }
                        result = prompt_done(pr, s, redraw);
                        free(s as *mut ::core::ffi::c_void);
                        return result;
                    }
                    27 | 35184372088923 | 35184372088931 | 35184372088935 => {
                        return prompt_done(
                            pr,
                            ::core::ptr::null::<::core::ffi::c_char>(),
                            redraw,
                        );
                    }
                    35184372088946 => {
                        if !(*pr).flags & PROMPT_INCREMENTAL == 0 {
                            if (*(*pr).buffer.offset(0isize)).size as ::core::ffi::c_int
                                == 0 as ::core::ffi::c_int
                            {
                                prefix = '=' as ::core::ffi::c_char;
                                free((*pr).buffer as *mut ::core::ffi::c_void);
                                (*pr).buffer = utf8_fromcstr((*pr).last);
                                (*pr).index = utf8_strlen((*pr).buffer);
                            } else {
                                prefix = '-' as ::core::ffi::c_char;
                            }
                            break '_changed;
                        }
                    }
                    35184372088947 => {
                        if !(*pr).flags & PROMPT_INCREMENTAL == 0 {
                            if (*(*pr).buffer.offset(0isize)).size as ::core::ffi::c_int
                                == 0 as ::core::ffi::c_int
                            {
                                prefix = '=' as ::core::ffi::c_char;
                                free((*pr).buffer as *mut ::core::ffi::c_void);
                                (*pr).buffer = utf8_fromcstr((*pr).last);
                                (*pr).index = utf8_strlen((*pr).buffer);
                            } else {
                                prefix = '+' as ::core::ffi::c_char;
                            }
                            break '_changed;
                        }
                    }
                    35184372088950 => {
                        (*pr).flags |= PROMPT_QUOTENEXT;
                    }
                    _ => {
                        break '_append_key;
                    }
                }
                *redraw = 1 as ::core::ffi::c_int;
                return prompt_key_result::PROMPT_KEY_HANDLED;
            }
        }
        if key <= 0x7f as key_code {
            utf8_set(&raw mut tmp, key as u_char);
            if key <= 0x1f as key_code || key == 0x7f as key_code {
                tmp.width = 2 as u_char;
            }
        } else if key & KEYC_MASK_TYPE
            == (key_code_type::KEYC_TYPE_UNICODE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong) << 32 as ::core::ffi::c_int
            && key & KEYC_MASK_KEY > 0x7f as ::core::ffi::c_ulonglong
        {
            utf8_to_data(key as utf8_char, &raw mut tmp);
            if tmp.size as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
                return prompt_key_result::PROMPT_KEY_HANDLED;
            }
        } else {
            return prompt_key_result::PROMPT_KEY_HANDLED
        }
        (*pr).buffer = xreallocarray(
            (*pr).buffer as *mut ::core::ffi::c_void,
            size.wrapping_add(2 as size_t),
            ::core::mem::size_of::<utf8_data>(),
        ) as *mut utf8_data;
        if (*pr).index == size {
            utf8_copy((*pr).buffer.offset((*pr).index as isize), &raw mut tmp);
            (*pr).index = (*pr).index.wrapping_add(1);
            (*(*pr).buffer.offset((*pr).index as isize)).size = 0 as u_char;
        } else {
            memmove(
                (*pr)
                    .buffer
                    .offset((*pr).index as isize)
                    .offset(1 as ::core::ffi::c_int as isize)
                    as *mut ::core::ffi::c_void,
                (*pr).buffer.offset((*pr).index as isize) as *const ::core::ffi::c_void,
                size
                    .wrapping_add(1 as size_t)
                    .wrapping_sub((*pr).index)
                    .wrapping_mul(::core::mem::size_of::<utf8_data>()),
            );
            utf8_copy((*pr).buffer.offset((*pr).index as isize), &raw mut tmp);
            (*pr).index = (*pr).index.wrapping_add(1);
        }
        if (*pr).flags & PROMPT_SINGLE != 0 {
            if utf8_strlen((*pr).buffer) != 1 as size_t {
                (*pr).closed = 1 as ::core::ffi::c_int;
                result = prompt_key_result::PROMPT_KEY_CLOSE;
            } else {
                s = utf8_tocstr((*pr).buffer);
                result = prompt_done(pr, s, redraw);
                free(s as *mut ::core::ffi::c_void);
            }
        }
    }
    *redraw = 1 as ::core::ffi::c_int;
    if (*pr).flags & PROMPT_INCREMENTAL != 0 {
        s = utf8_tocstr((*pr).buffer);
        xasprintf(
            &raw mut cp,
            b"%c%s\0".as_ptr() as *const ::core::ffi::c_char,
            prefix as ::core::ffi::c_int,
            s,
        );
        prompt_fire_callback(
            pr,
            cp,
            prompt_key_result::PROMPT_KEY_HANDLED,
            ::core::ptr::null_mut::<::core::ffi::c_int>(),
        );
        free(cp as *mut ::core::ffi::c_void);
        free(s as *mut ::core::ffi::c_void);
    }
    return result;
}
unsafe extern "C" fn prompt_complete_add(
    mut list: *mut *mut *mut ::core::ffi::c_char,
    mut size: *mut u_int,
    mut s: *const ::core::ffi::c_char,
) {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < *size {
        if strcmp(*(*list).offset(i as isize), s) == 0 as ::core::ffi::c_int {
            return;
        }
        i = i.wrapping_add(1);
    }
    *list = xreallocarray(
        *list as *mut ::core::ffi::c_void,
        (*size).wrapping_add(1 as u_int) as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    let c2rust_fresh0 = *size;
    *size = (*size).wrapping_add(1);
    *(*list).offset(c2rust_fresh0 as isize) = xstrdup(s);
}
unsafe extern "C" fn prompt_complete_commands(
    mut size: *mut u_int,
    mut s: *const ::core::ffi::c_char,
) -> *mut *mut ::core::ffi::c_char {
    let mut list: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut tmp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cmdent: *mut *const cmd_entry = ::core::ptr::null_mut::<*const cmd_entry>();
    let mut slen: size_t = strlen(s);
    let mut valuelen: size_t = 0;
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    *size = 0 as u_int;
    cmdent = &raw mut cmd_table as *mut *const cmd_entry;
    while !(*cmdent).is_null() {
        if strncmp((**cmdent).name, s, slen) == 0 as ::core::ffi::c_int {
            prompt_complete_add(&raw mut list, size, (**cmdent).name);
        }
        cmdent = cmdent.offset(1);
    }
    o = options_get_only(
        global_options,
        b"command-alias\0".as_ptr() as *const ::core::ffi::c_char,
    );
    's_89: {
        if !o.is_null() {
            a = options_array_first(o);
            loop {
                if a.is_null() {
                    break 's_89;
                }
                value = (*options_array_item_value(a)).string;
                cp = strchr(value, '=' as ::core::ffi::c_int)
                    as *const ::core::ffi::c_char;
                if !cp.is_null() {
                    valuelen = cp.offset_from(value) as size_t;
                    if !(slen > valuelen
                        || strncmp(value, s, slen) != 0 as ::core::ffi::c_int)
                    {
                        xasprintf(
                            &raw mut tmp,
                            b"%.*s\0".as_ptr() as *const ::core::ffi::c_char,
                            valuelen as ::core::ffi::c_int,
                            value,
                        );
                        prompt_complete_add(&raw mut list, size, tmp);
                        free(tmp as *mut ::core::ffi::c_void);
                    }
                }
                a = options_array_next(a);
            }
        }
    }
    return list;
}
unsafe extern "C" fn prompt_complete_prefix(
    mut list: *mut *mut ::core::ffi::c_char,
    mut size: u_int,
) -> *mut ::core::ffi::c_char {
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut i: u_int = 0;
    let mut j: size_t = 0;
    if list.is_null() || size == 0 as u_int {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    out = xstrdup(*list.offset(0isize));
    i = 1 as u_int;
    while i < size {
        j = 0 as size_t;
        while *out.offset(j as isize) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
            && *(*list.offset(i as isize)).offset(j as isize) as ::core::ffi::c_int
                != '\0' as ::core::ffi::c_int
        {
            if *out.offset(j as isize) as ::core::ffi::c_int
                != *(*list.offset(i as isize)).offset(j as isize) as ::core::ffi::c_int
            {
                break;
            }
            j = j.wrapping_add(1);
        }
        *out.offset(j as isize) = '\0' as ::core::ffi::c_char;
        i = i.wrapping_add(1);
    }
    return out;
}
unsafe extern "C" fn prompt_complete_sort(
    mut a: *const ::core::ffi::c_void,
    mut b: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut aa: *mut *const ::core::ffi::c_char = a as *mut *const ::core::ffi::c_char;
    let mut bb: *mut *const ::core::ffi::c_char = b as *mut *const ::core::ffi::c_char;
    return strcmp(*aa, *bb);
}
unsafe extern "C" fn prompt_clear_complete(mut pr: *mut prompt) {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < (*pr).complete_size {
        free(*(*pr).complete_list.offset(i as isize) as *mut ::core::ffi::c_void);
        i = i.wrapping_add(1);
    }
    free((*pr).complete_list as *mut ::core::ffi::c_void);
    (*pr).complete_list = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    (*pr).complete_size = 0 as u_int;
    free((*pr).complete_display as *mut ::core::ffi::c_void);
    (*pr).complete_display = ::core::ptr::null_mut::<::core::ffi::c_char>();
}
unsafe extern "C" fn prompt_store_complete(
    mut pr: *mut prompt,
    mut list: *mut *mut ::core::ffi::c_char,
    mut size: u_int,
) {
    let mut display: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut i: u_int = 0;
    prompt_clear_complete(pr);
    (*pr).complete_list = list;
    (*pr).complete_size = size;
    display = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    i = 0 as u_int;
    while i < size {
        xasprintf(
            &raw mut cp,
            b"%s %s\0".as_ptr() as *const ::core::ffi::c_char,
            display,
            *list.offset(i as isize),
        );
        free(display as *mut ::core::ffi::c_void);
        display = cp;
        i = i.wrapping_add(1);
    }
    (*pr).complete_display = display;
}
unsafe extern "C" fn prompt_complete(
    mut pr: *mut prompt,
    mut word: *const ::core::ffi::c_char,
    mut offset: u_int,
) -> *mut ::core::ffi::c_char {
    let mut list: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut size: u_int = 0 as u_int;
    let mut i: u_int = 0;
    if (*pr).r#type.0 != prompt_type::PROMPT_TYPE_COMMAND.0 || offset != 0 as u_int
        || *word as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    list = prompt_complete_commands(&raw mut size, word);
    if size == 0 as u_int {
        free(list as *mut ::core::ffi::c_void);
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    qsort(
        list as *mut ::core::ffi::c_void,
        size as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
        Some(
            prompt_complete_sort
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    );
    i = 0 as u_int;
    while i < size {
        log_debug(
            b"complete %u: %s\0".as_ptr() as *const ::core::ffi::c_char,
            i,
            *list.offset(i as isize),
        );
        i = i.wrapping_add(1);
    }
    if size == 1 as u_int {
        xasprintf(
            &raw mut out,
            b"%s \0".as_ptr() as *const ::core::ffi::c_char,
            *list.offset(0isize),
        );
    } else {
        out = prompt_complete_prefix(list, size);
    }
    if !out.is_null() && strcmp(word, out) == 0 as ::core::ffi::c_int {
        free(out as *mut ::core::ffi::c_void);
        out = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    if !out.is_null() || size <= 1 as u_int {
        i = 0 as u_int;
        while i < size {
            free(*list.offset(i as isize) as *mut ::core::ffi::c_void);
            i = i.wrapping_add(1);
        }
        free(list as *mut ::core::ffi::c_void);
        return out;
    }
    prompt_store_complete(pr, list, size);
    return ::core::ptr::null_mut::<::core::ffi::c_char>();
}
#[unsafe(export_name = "prompt_type")]
pub unsafe extern "C" fn prompt_type_0(
    mut r#type: *const ::core::ffi::c_char,
) -> prompt_type {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < PROMPT_NTYPES as u_int {
        if strcmp(r#type, prompt_type_string(prompt_type(i))) == 0 as ::core::ffi::c_int
        {
            return prompt_type(i);
        }
        i = i.wrapping_add(1);
    }
    return prompt_type::PROMPT_TYPE_INVALID;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn prompt_type_string(
    mut r#type: prompt_type,
) -> *const ::core::ffi::c_char {
    match r#type {
        prompt_type::PROMPT_TYPE_COMMAND => {
            return b"command\0".as_ptr() as *const ::core::ffi::c_char;
        }
        prompt_type::PROMPT_TYPE_SEARCH => {
            return b"search\0".as_ptr() as *const ::core::ffi::c_char;
        }
        prompt_type::PROMPT_TYPE_INVALID => {
            return b"invalid\0".as_ptr() as *const ::core::ffi::c_char;
        }
        _ => {}
    }
    return b"unknown\0".as_ptr() as *const ::core::ffi::c_char;
}
