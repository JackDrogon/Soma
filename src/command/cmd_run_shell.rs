use crate::src::platform::libc_bindings::{free, memcpy, strtod, toupper};
pub use crate::src::app::server_client::{client, key_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::tty::tty;
use crate::runtime::backend::soma_event_release as event_release;

pub use crate::src::command::arguments::args;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::command::cmd::{cmd, cmd_retval};
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, window, window_pane};
pub use crate::src::mux::window::window_mode_entry;
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;

pub use crate::src::environment::environ;

pub use crate::src::command::cmd_queue::cmdq_state;

pub use crate::src::process::job::job;

pub use crate::src::command::arguments::args_command_state;

pub use crate::src::command::cmd::cmd_entry;
pub use crate::src::command::cmd::{cmd_entry_flag, cmd_find_type};
pub use crate::src::command::arguments::{args_parse, args_parse_type};

unsafe extern "C" {
    #[link_name = "soma_event_add"]
    unsafe fn event_add(ev: *mut event, timeout: *const timeval) -> ::core::ffi::c_int;
    #[link_name = "soma_event_del"]
    unsafe fn event_del(_: *mut event) -> ::core::ffi::c_int;
    #[link_name = "soma_event_active"]
    unsafe fn event_active(
        ev: *mut event,
        res: ::core::ffi::c_int,
        ncalls: ::core::ffi::c_short,
    );
    #[link_name = "soma_event_set"]
    unsafe fn event_set(
        _: *mut event,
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
    );
    #[link_name = "soma_evbuffer_get_length"]
    unsafe fn evbuffer_get_length(buf: *const evbuffer) -> size_t;
    #[link_name = "soma_evbuffer_readln"]
    unsafe fn evbuffer_readln(
        buffer: *mut evbuffer,
        n_read_out: *mut size_t,
        eol_style: evbuffer_eol_style,
    ) -> *mut ::core::ffi::c_char;
    #[link_name = "soma_evbuffer_pullup"]
    unsafe fn evbuffer_pullup(
        buf: *mut evbuffer,
        size: ssize_t,
    ) -> *mut ::core::ffi::c_uchar;
    #[link_name = "soma_bufferevent_get_input"]
    unsafe fn bufferevent_get_input(bufev: *mut bufferevent) -> *mut evbuffer;
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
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
    unsafe fn format_expand(
        _: *mut format_tree,
        _: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn format_create_from_target(_: *mut cmdq_item) -> *mut format_tree;
    unsafe fn job_run(
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
        _: *mut environ,
        _: *mut session,
        _: *const ::core::ffi::c_char,
        _: job_update_cb,
        _: job_complete_cb,
        _: job_free_cb,
        _: *mut ::core::ffi::c_void,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> *mut job;
    unsafe fn job_get_status(_: *mut job) -> ::core::ffi::c_int;
    unsafe fn job_get_data(_: *mut job) -> *mut ::core::ffi::c_void;
    unsafe fn job_get_event(_: *mut job) -> *mut bufferevent;
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn args_get(_: *mut args, _: u_char) -> *const ::core::ffi::c_char;
    unsafe fn args_count(_: *mut args) -> u_int;
    unsafe fn args_string(_: *mut args, _: u_int) -> *const ::core::ffi::c_char;
    unsafe fn args_make_commands_prepare(
        _: *mut cmd,
        _: *mut cmdq_item,
        _: u_int,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> *mut args_command_state;
    unsafe fn args_make_commands(
        _: *mut args_command_state,
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut cmd_list;
    unsafe fn args_make_commands_free(_: *mut args_command_state);
    unsafe fn cmd_find_from_nothing(
        _: *mut cmd_find_state,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmd_list_free(_: *mut cmd_list);
    unsafe fn cmdq_get_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_get_target_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_get_state(_: *mut cmdq_item) -> *mut cmdq_state;
    unsafe fn cmdq_get_target(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_get_command(_: *mut cmd_list, _: *mut cmdq_state) -> *mut cmdq_item;
    unsafe fn cmdq_insert_after(_: *mut cmdq_item, _: *mut cmdq_item) -> *mut cmdq_item;
    unsafe fn cmdq_append(_: *mut client, _: *mut cmdq_item) -> *mut cmdq_item;
    unsafe fn cmdq_continue(_: *mut cmdq_item);
    unsafe fn cmdq_print(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn server_client_unref(_: *mut client);
    unsafe fn server_client_get_cwd(
        _: *mut client,
        _: *mut session,
    ) -> *const ::core::ffi::c_char;
    unsafe fn status_message_set(
        _: *mut client,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn window_pane_find_by_id(_: u_int) -> *mut window_pane;
    unsafe fn window_pane_set_mode(
        _: *mut window_pane,
        _: *mut window_pane,
        _: *const crate::src::mux::window::window_mode,
        _: *mut cmdq_item,
        _: *mut cmd_find_state,
        _: *mut args,
    ) -> ::core::ffi::c_int;
    static window_view_mode: crate::src::mux::window::window_mode;
    unsafe fn window_copy_add(
        _: *mut window_pane,
        _: ::core::ffi::c_int,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn session_add_ref(_: *mut session, _: *const ::core::ffi::c_char);
    unsafe fn session_remove_ref(_: *mut session, _: *const ::core::ffi::c_char);
}
pub use crate::src::platform::libc_bindings::{
    __suseconds_t, __time_t, size_t, ssize_t, time_t, timeval, u_char, u_int, u_short,
};
pub use crate::runtime::{bufferevent, evbuffer, evbuffer_eol_style, event};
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
pub type job_update_cb = Option<unsafe extern "C" fn(*mut job) -> ()>;
pub type job_complete_cb = Option<unsafe extern "C" fn(*mut job) -> ()>;
pub type job_free_cb = Option<unsafe extern "C" fn(*mut ::core::ffi::c_void) -> ()>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_run_shell_data {
    pub client: *mut client,
    pub cmd: *mut ::core::ffi::c_char,
    pub state: *mut args_command_state,
    pub cwd: *mut ::core::ffi::c_char,
    pub item: *mut cmdq_item,
    pub s: *mut session,
    pub wp_id: ::core::ffi::c_int,
    pub timer: event,
    pub flags: ::core::ffi::c_int,
}
pub const EV_TIMEOUT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_FIND_CANFAIL: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const JOB_NOWAIT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const JOB_SHOWSTDERR: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_run_shell_entry: cmd_entry = cmd_entry {
    name: b"run-shell\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"run\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"bd:Ct:Es:c:\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: -1 as ::core::ffi::c_int,
        cb: Some(
            cmd_run_shell_args_parse
                as unsafe extern "C" fn(
                    *mut args,
                    u_int,
                    *mut *mut ::core::ffi::c_char,
                ) -> args_parse_type,
        ),
    },
    usage: b"[-bCE] [-c start-directory] [-d delay] [-t target-pane] [shell-command [argument ...]]\0"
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
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_run_shell_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_run_shell_args_parse(
    mut args: *mut args,
    _idx: u_int,
    _cause: *mut *mut ::core::ffi::c_char,
) -> args_parse_type {
    if args_has(args, 'C' as u_char) != 0 {
        return args_parse_type::ARGS_PARSE_COMMANDS_OR_STRING;
    }
    return args_parse_type::ARGS_PARSE_STRING;
}
unsafe extern "C" fn cmd_run_shell_print(
    mut job: *mut job,
    mut msg: *const ::core::ffi::c_char,
) {
    let mut cdata: *mut cmd_run_shell_data = job_get_data(job)
        as *mut cmd_run_shell_data;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    if (*cdata).wp_id != -1 as ::core::ffi::c_int {
        wp = window_pane_find_by_id((*cdata).wp_id as u_int);
    }
    if wp.is_null() {
        if !(*cdata).item.is_null() {
            cmdq_print(
                (*cdata).item,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                msg,
            );
            return;
        }
        if !(*cdata).client.is_null() && !(*(*cdata).client).session.is_null() {
            wp = (*(*(*(*(*cdata).client).session).curw).window).active;
        }
        if wp.is_null()
            && cmd_find_from_nothing(&raw mut fs, 0 as ::core::ffi::c_int)
                == 0 as ::core::ffi::c_int
        {
            wp = fs.wp;
        }
        if wp.is_null() {
            return;
        }
    }
    wme = (*wp).modes.tqh_first;
    if wme.is_null() || (*wme).mode != &raw const window_view_mode {
        window_pane_set_mode(
            wp,
            ::core::ptr::null_mut::<window_pane>(),
            &raw const window_view_mode,
            ::core::ptr::null_mut::<cmdq_item>(),
            ::core::ptr::null_mut::<cmd_find_state>(),
            ::core::ptr::null_mut::<args>(),
        );
    }
    window_copy_add(
        wp,
        1 as ::core::ffi::c_int,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        msg,
    );
}
unsafe extern "C" fn cmd_run_shell_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut cdata: *mut cmd_run_shell_data = ::core::ptr::null_mut::<
        cmd_run_shell_data,
    >();
    let mut c: *mut client = cmdq_get_client(item);
    let mut tc: *mut client = cmdq_get_target_client(item);
    let mut s: *mut session = (*target).s;
    let mut wp: *mut window_pane = (*target).wp;
    let mut delay: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut cmd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut d: ::core::ffi::c_double = 0.;
    let mut tv: timeval = timeval { tv_sec: 0, tv_usec: 0 };
    let mut end: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut key: [::core::ffi::c_char; 16] = [0; 16];
    let mut i: u_int = 0;
    let mut wait: ::core::ffi::c_int = (args_has(args, 'b' as u_char) == 0)
        as ::core::ffi::c_int;
    delay = args_get(args, 'd' as u_char);
    if !delay.is_null() {
        d = strtod(delay, &raw mut end);
        if *end as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            cmdq_error(
                item,
                b"invalid delay time: %s\0".as_ptr() as *const ::core::ffi::c_char,
                delay,
            );
            return cmd_retval::CMD_RETURN_ERROR;
        }
    } else if args_count(args) == 0 as u_int {
        return cmd_retval::CMD_RETURN_NORMAL
    }
    cdata = xcalloc(1 as size_t, ::core::mem::size_of::<cmd_run_shell_data>())
        as *mut cmd_run_shell_data;
    if args_has(args, 'C' as u_char) == 0 {
        cmd = args_string(args, 0 as u_int);
        if !cmd.is_null() {
            ft = format_create_from_target(item);
            i = 1 as u_int;
            while i < args_count(args) {
                xsnprintf(
                    &raw mut key as *mut ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 16]>(),
                    b"%u\0".as_ptr() as *const ::core::ffi::c_char,
                    i,
                );
                format_add(
                    ft,
                    &raw mut key as *mut ::core::ffi::c_char,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    args_string(args, i),
                );
                i = i.wrapping_add(1);
            }
            (*cdata).cmd = format_expand(ft, cmd);
            format_free(ft);
        }
    } else {
        (*cdata).state = args_make_commands_prepare(
            self_0,
            item,
            0 as u_int,
            ::core::ptr::null::<::core::ffi::c_char>(),
            wait,
            1 as ::core::ffi::c_int,
        );
    }
    if args_has(args, 't' as u_char) != 0 && !wp.is_null() {
        (*cdata).wp_id = (*wp).id as ::core::ffi::c_int;
    } else {
        (*cdata).wp_id = -1 as ::core::ffi::c_int;
    }
    if wait != 0 {
        (*cdata).client = c;
        (*cdata).item = item;
    } else {
        (*cdata).client = tc;
        (*cdata).flags |= JOB_NOWAIT;
    }
    if !(*cdata).client.is_null() {
        (*(*cdata).client).references += 1;
    }
    if args_has(args, 'c' as u_char) != 0 {
        (*cdata).cwd = xstrdup(args_get(args, 'c' as u_char));
    } else {
        (*cdata).cwd = xstrdup(server_client_get_cwd(c, s));
    }
    if args_has(args, 'E' as u_char) != 0 {
        (*cdata).flags |= JOB_SHOWSTDERR;
    }
    (*cdata).s = s;
    if !s.is_null() {
        session_add_ref(
            s,
            b"cmd_run_shell_exec\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    event_set(
        &raw mut (*cdata).timer,
        -1 as ::core::ffi::c_int,
        0 as ::core::ffi::c_short,
        Some(
            cmd_run_shell_timer
                as unsafe extern "C" fn(
                    ::core::ffi::c_int,
                    ::core::ffi::c_short,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        cdata as *mut ::core::ffi::c_void,
    );
    if !delay.is_null() {
        tv.tv_usec = 0 as __suseconds_t;
        tv.tv_sec = tv.tv_usec as __time_t;
        tv.tv_sec = d as time_t as __time_t;
        tv.tv_usec = ((d - tv.tv_sec as ::core::ffi::c_double)
            * 1000000 as ::core::ffi::c_uint as ::core::ffi::c_double) as __suseconds_t;
        event_add(&raw mut (*cdata).timer, &raw mut tv);
    } else {
        event_active(&raw mut (*cdata).timer, EV_TIMEOUT, 1 as ::core::ffi::c_short);
    }
    if wait == 0 {
        return cmd_retval::CMD_RETURN_NORMAL;
    }
    return cmd_retval::CMD_RETURN_WAIT;
}
unsafe extern "C" fn cmd_run_shell_timer(
    _fd: ::core::ffi::c_int,
    _events: ::core::ffi::c_short,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut cdata: *mut cmd_run_shell_data = arg as *mut cmd_run_shell_data;
    let mut c: *mut client = (*cdata).client;
    let mut cmd: *const ::core::ffi::c_char = (*cdata).cmd;
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if (*cdata).state.is_null() {
        if cmd.is_null() {
            if !(*cdata).item.is_null() {
                cmdq_continue((*cdata).item);
            }
            cmd_run_shell_free(cdata as *mut ::core::ffi::c_void);
            return;
        }
        if job_run(
                cmd,
                0 as ::core::ffi::c_int,
                ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
                ::core::ptr::null_mut::<environ>(),
                (*cdata).s,
                (*cdata).cwd,
                None,
                Some(cmd_run_shell_callback as unsafe extern "C" fn(*mut job) -> ()),
                Some(
                    cmd_run_shell_free
                        as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
                ),
                cdata as *mut ::core::ffi::c_void,
                (*cdata).flags,
                -1 as ::core::ffi::c_int,
                -1 as ::core::ffi::c_int,
            )
            .is_null()
        {
            if (*cdata).item.is_null() {
                status_message_set(
                    c,
                    -1 as ::core::ffi::c_int,
                    1 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    b"failed to run command: %s\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    cmd,
                );
            } else {
                cmdq_error(
                    (*cdata).item,
                    b"failed to run command: %s\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    cmd,
                );
                cmdq_continue((*cdata).item);
            }
            cmd_run_shell_free(cdata as *mut ::core::ffi::c_void);
        }
        return;
    }
    cmdlist = args_make_commands(
        (*cdata).state,
        0 as ::core::ffi::c_int,
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        &raw mut error,
    );
    if cmdlist.is_null() {
        if (*cdata).item.is_null() {
            *error = toupper(*error as u_char as ::core::ffi::c_int)
                as ::core::ffi::c_char;
            status_message_set(
                c,
                -1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                error,
            );
        } else {
            cmdq_error(
                (*cdata).item,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                error,
            );
        }
        free(error as *mut ::core::ffi::c_void);
    } else if item.is_null() {
        new_item = cmdq_get_command(cmdlist, ::core::ptr::null_mut::<cmdq_state>());
        cmdq_append(c, new_item);
        cmd_list_free(cmdlist);
    } else {
        new_item = cmdq_get_command(cmdlist, cmdq_get_state(item));
        cmdq_insert_after(item, new_item);
        cmd_list_free(cmdlist);
    }
    if !(*cdata).item.is_null() {
        cmdq_continue((*cdata).item);
    }
    cmd_run_shell_free(cdata as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn cmd_run_shell_callback(mut job: *mut job) {
    let mut cdata: *mut cmd_run_shell_data = job_get_data(job)
        as *mut cmd_run_shell_data;
    let mut event: *mut bufferevent = job_get_event(job);
    let mut item: *mut cmdq_item = (*cdata).item;
    let mut cmd: *mut ::core::ffi::c_char = (*cdata).cmd;
    let mut msg: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut size: size_t = 0;
    let mut retcode: ::core::ffi::c_int = 0;
    let mut status: ::core::ffi::c_int = 0;
    loop {
        line = evbuffer_readln(
            bufferevent_get_input(event),
            ::core::ptr::null_mut::<size_t>(),
            evbuffer_eol_style::EVBUFFER_EOL_LF,
        );
        if !line.is_null() {
            cmd_run_shell_print(job, line);
            free(line as *mut ::core::ffi::c_void);
        }
        if line.is_null() {
            break;
        }
    }
    size = evbuffer_get_length(bufferevent_get_input(event) as *const evbuffer);
    if size != 0 as size_t {
        line = xmalloc(size.wrapping_add(1 as size_t)) as *mut ::core::ffi::c_char;
        memcpy(
            line as *mut ::core::ffi::c_void,
            evbuffer_pullup(bufferevent_get_input(event), -1 as ssize_t)
                as *const ::core::ffi::c_void,
            size,
        );
        *line.offset(size as isize) = '\0' as ::core::ffi::c_char;
        cmd_run_shell_print(job, line);
        free(line as *mut ::core::ffi::c_void);
    }
    status = job_get_status(job);
    if status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
        retcode = (status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int;
        if retcode != 0 as ::core::ffi::c_int {
            xasprintf(
                &raw mut msg,
                b"'%s' returned %d\0".as_ptr() as *const ::core::ffi::c_char,
                cmd,
                retcode,
            );
        }
    } else if ((status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int)
        as ::core::ffi::c_schar as ::core::ffi::c_int >> 1 as ::core::ffi::c_int
        > 0 as ::core::ffi::c_int
    {
        retcode = status & 0x7f as ::core::ffi::c_int;
        xasprintf(
            &raw mut msg,
            b"'%s' terminated by signal %d\0".as_ptr() as *const ::core::ffi::c_char,
            cmd,
            retcode,
        );
        retcode += 128 as ::core::ffi::c_int;
    } else {
        retcode = 0 as ::core::ffi::c_int;
    }
    if !msg.is_null() {
        cmd_run_shell_print(job, msg);
    }
    free(msg as *mut ::core::ffi::c_void);
    if !item.is_null() {
        if !cmdq_get_client(item).is_null() && (*cmdq_get_client(item)).session.is_null()
        {
            (*cmdq_get_client(item)).retval = retcode;
        }
        cmdq_continue(item);
    }
}
unsafe extern "C" fn cmd_run_shell_free(mut data: *mut ::core::ffi::c_void) {
    let mut cdata: *mut cmd_run_shell_data = data as *mut cmd_run_shell_data;
    event_release(&raw mut (*cdata).timer);
    if !(*cdata).s.is_null() {
        session_remove_ref(
            (*cdata).s,
            b"cmd_run_shell_free\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !(*cdata).client.is_null() {
        server_client_unref((*cdata).client);
    }
    if !(*cdata).state.is_null() {
        args_make_commands_free((*cdata).state);
    }
    free((*cdata).cwd as *mut ::core::ffi::c_void);
    free((*cdata).cmd as *mut ::core::ffi::c_void);
    free(cdata as *mut ::core::ffi::c_void);
}
