pub use crate::app::server_client::{client, key_event, mouse_event};
use std::ffi::{CStr, CString};

use crate::app::driver::IoContext;
use crate::app::server_client::{server_client_get_cwd, server_client_remove_pane};
use crate::command::cmd::cmd_retval;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::cmdq_complete_pending;
use crate::environment::{self as environment, EnvironmentValue, environ};
use crate::mux::model::{ModelHandle, PaneKey, SessionKey, WindowKey};
use crate::mux::session::{session_add_ref, session_remove_ref};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::pane::{PaneSpawnData, pane_child_exec};
use crate::process::{
    ChildArgv, ChildCString, ChildEnvp, ExecSignalState, PreparedArgv, PreparedEnvironment,
    PreparedShellArgv0, PwdMode,
};
pub use crate::terminal::tty::tty;

pub use crate::command::arguments::args;
pub use crate::command::cmd::cmds;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
pub use crate::format::format_tree;
pub use crate::mux::session::session;
pub use crate::mux::window::layout_cell;
pub use crate::mux::window::{window, window_pane, winlink, winlink_stack, winlinks};
pub use crate::process::proc::tmuxpeer;
pub use crate::terminal::input::input_ctx;
use crate::terminal::input::input_free;
pub use crate::terminal::input::input_request;
pub use crate::terminal::screen::screen;
pub use crate::terminal::tty_term::tty_code;

pub use crate::config::options::options_entry;

pub use crate::events::payload::event_payload;

use crate::mux::window::{window_add_ref, window_create, window_remove_ref};

unsafe extern "C" {
    unsafe fn fdforkpty(
        _: ::core::ffi::c_int,
        _: *mut ::core::ffi::c_int,
        _: *mut ::core::ffi::c_char,
        _: *mut termios,
        _: *mut winsize,
    ) -> pid_t;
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
    static mut global_options: *mut options;
    static mut ptm_fd: ::core::ffi::c_int;
    unsafe fn checkshell(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn find_home() -> *const ::core::ffi::c_char;
    unsafe fn format_single(
        _: *mut cmdq_item,
        _: *const ::core::ffi::c_char,
        _: *mut client,
        _: *mut session,
        _: *mut winlink,
        _: *mut window_pane,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn event_payload_create() -> *mut event_payload;
    unsafe fn event_payload_set_target(_: *mut event_payload, _: *mut cmd_find_state);
    unsafe fn event_payload_set_string(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn event_payload_set_int(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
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
    unsafe fn events_fire_window(_: *const ::core::ffi::c_char, _: *mut window);
    unsafe fn events_fire_winlink(_: *const ::core::ffi::c_char, _: *mut winlink);
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn options_set_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_longlong,
    ) -> *mut options_entry;
    unsafe fn environ_for_session(_: *mut session, _: ::core::ffi::c_int) -> *mut environ;
    unsafe fn cmd_find_from_winlink_pane(
        _: *mut cmd_find_state,
        _: *mut winlink,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    );
    unsafe fn cmd_log_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn cmd_copy_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut *mut ::core::ffi::c_char;
    unsafe fn cmd_free_argv(_: ::core::ffi::c_int, _: *mut *mut ::core::ffi::c_char);
    unsafe fn cmd_stringify_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn cmdq_get_client(_: *mut cmdq_item) -> *mut client;
    unsafe fn cmdq_get_target(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    static mut clients: clients;
    unsafe fn default_window_size(
        _: *mut client,
        _: *mut session,
        _: *mut window,
        _: *mut u_int,
        _: *mut u_int,
        _: *mut u_int,
        _: *mut u_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn screen_reinit(_: *mut screen, _: ::core::ffi::c_int);
    unsafe fn winlink_find_by_index(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn winlink_add(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn winlink_set_window(_: *mut winlink, _: *mut window);
    unsafe fn winlink_remove(_: *mut winlinks, _: *mut winlink);
    unsafe fn winlink_stack_remove(_: *mut winlink_stack, _: *mut winlink);
    unsafe fn window_pane_set_event(_: *mut window_pane);
    unsafe fn window_set_active_pane(
        _: *mut window,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn window_redraw_active_switch(_: *mut window, _: *mut window_pane);
    unsafe fn window_add_pane(
        _: *mut window,
        _: *mut window_pane,
        _: u_int,
        _: ::core::ffi::c_int,
    ) -> *mut window_pane;
    unsafe fn window_push_zoom(
        _: *mut window,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn window_pop_zoom(_: *mut window) -> ::core::ffi::c_int;
    unsafe fn window_remove_pane(_: *mut window, _: *mut window_pane);
    unsafe fn window_pane_index(_: *mut window_pane, _: *mut u_int) -> ::core::ffi::c_int;
    unsafe fn window_destroy_panes(_: *mut window);
    unsafe fn window_pane_resize(_: *mut window_pane, _: u_int, _: u_int);
    unsafe fn window_pane_reset_mode_all(_: *mut window_pane);
    unsafe fn window_set_fill_cells(_: *mut window);
    unsafe fn layout_init(_: *mut window, _: *mut window_pane);
    unsafe fn layout_free(_: *mut window, _: ::core::ffi::c_int);
    unsafe fn layout_assign_pane(_: *mut layout_cell, _: *mut window_pane, _: ::core::ffi::c_int);
    unsafe fn layout_floating_pane(
        _: *mut window,
        _: *mut window_pane,
        _: *mut layout_geometry,
    ) -> *mut layout_cell;
    unsafe fn layout_close_pane(_: *mut window_pane);
    unsafe fn default_window_name(_: *mut window) -> *mut ::core::ffi::c_char;
    unsafe fn control_reset_pane(_: *mut client, _: *mut window_pane);
    unsafe fn session_select(_: *mut session, _: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn session_group_synchronize_from(_: *mut session);
    unsafe fn server_redraw_window(_: *mut window);
    unsafe fn server_redraw_window_borders(_: *mut window);
    unsafe fn server_status_window(_: *mut window);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
use crate::platform::libc_bindings::{
    __errno_location, chdir, close, fclose, fdopen, fopen, fread, free, fseeko, ftello, fwrite,
    getcwd, malloc, memset, mkstemp, sigfillset, sigprocmask, strerror, unlink,
};
pub use crate::platform::libc_bindings::{
    __off_t, FILE, SEEK_END, SEEK_SET, SIG_BLOCK, SIG_SETMASK, SIGHUP, SIZE_MAX, cc_t, off_t,
    pid_t, sigset_t, size_t, termios, timeval, u_char, u_int, u_short, uint64_t, uintmax_t,
    winsize,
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
pub type overlay_resize_cb =
    Option<unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> ()>;
pub type overlay_free_cb =
    Option<unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> ()>;
pub type overlay_key_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *mut ::core::ffi::c_void,
        *mut key_event,
    ) -> ::core::ffi::c_int,
>;
pub type key_code = ::core::ffi::c_ulonglong;
pub type overlay_draw_cb =
    Option<unsafe extern "C" fn(*mut client, *mut ::core::ffi::c_void) -> ()>;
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
    pub key_table:
        Option<unsafe extern "C" fn(*mut window_mode_entry) -> *const ::core::ffi::c_char>,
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
    pub formats: Option<unsafe extern "C" fn(*mut window_mode_entry, *mut format_tree) -> ()>,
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
pub struct spawn_editor_state {
    pub path: *mut ::core::ffi::c_char,
    pub pid: pid_t,
    pub cb: spawn_finish_edit_cb,
    pub arg: *mut ::core::ffi::c_void,
}
pub type spawn_finish_edit_cb =
    Option<unsafe extern "C" fn(*mut ::core::ffi::c_char, size_t, *mut ::core::ffi::c_void) -> ()>;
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
pub struct clients {
    pub tqh_first: *mut client,
    pub tqh_last: *mut *mut client,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct spawn_context {
    pub item: *mut cmdq_item,
    pub s: *mut session,
    pub wl: *mut winlink,
    pub tc: *mut client,
    pub wp0: *mut window_pane,
    pub lc: *mut layout_cell,
    pub name: *const ::core::ffi::c_char,
    pub argv: *mut *mut ::core::ffi::c_char,
    pub argc: ::core::ffi::c_int,
    pub environ: *mut environ,
    pub idx: ::core::ffi::c_int,
    pub cwd: *const ::core::ffi::c_char,
    pub flags: ::core::ffi::c_int,
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{_PATH_BSHELL, _PATH_DEFPATH, _PATH_TMP};
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const MODE_CRLF: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const PANE_EXITED: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const PANE_STATUSREADY: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const PANE_STATUSDRAWN: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const PANE_EMPTY: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const PANE_FLOATOVERZOOM: ::core::ffi::c_int = 0x200000 as ::core::ffi::c_int;
pub const WINDOW_ZOOMED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const WINLINK_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINLINK_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINLINK_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINLINK_ALERTFLAGS: ::core::ffi::c_int =
    WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const LAYOUT_CELL_FLOATING: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const SPAWN_KILL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const SPAWN_DETACHED: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const SPAWN_RESPAWN: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const SPAWN_NONOTIFY: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const SPAWN_EMPTY: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const SPAWN_ZOOM: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const SPAWN_FLOATING: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const SPAWN_MODAL: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const SPAWN_FLOATOVERZOOM: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;

pub(crate) enum RespawnTarget {
    Pane,
    Window,
}

struct OwnedRespawnArgv {
    argc: ::core::ffi::c_int,
    argv: *mut *mut ::core::ffi::c_char,
}

impl Drop for OwnedRespawnArgv {
    fn drop(&mut self) {
        unsafe {
            if !self.argv.is_null() {
                cmd_free_argv(self.argc, self.argv);
            }
        }
    }
}

struct OwnedRespawnEnvironment(*mut environ);

impl Drop for OwnedRespawnEnvironment {
    fn drop(&mut self) {
        unsafe { environment::environ_free(self.0) }
    }
}

struct RespawnModelPins {
    model: ModelHandle,
    session: SessionKey,
    window: WindowKey,
}

impl Drop for RespawnModelPins {
    fn drop(&mut self) {
        unsafe {
            let window = self.model.with_registry(|registry| {
                registry.window_mut(self.window).map(|w| w as *mut window)
            });
            if let Some(window) = window {
                window_remove_ref(
                    window,
                    b"respawn request\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            let session = self.model.with_registry(|registry| {
                registry
                    .session_mut(self.session)
                    .map(|s| s as *mut session)
            });
            if let Some(session) = session {
                session_remove_ref(
                    session,
                    b"respawn request\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
    }
}

pub(crate) struct OwnedRespawnRequest {
    item: *mut cmdq_item,
    pins: RespawnModelPins,
    session: SessionKey,
    window: WindowKey,
    pane: Option<PaneKey>,
    window_index: ::core::ffi::c_int,
    argv: OwnedRespawnArgv,
    environment: OwnedRespawnEnvironment,
    cwd: Option<CString>,
    flags: ::core::ffi::c_int,
}

unsafe fn respawn_snapshot_cwd(
    item: *mut cmdq_item,
    requested_cwd: *const ::core::ffi::c_char,
) -> Option<CString> {
    if requested_cwd.is_null() {
        return None;
    }

    let client = cmdq_get_client(item);
    let target_session = (*cmdq_get_target(item)).s;
    let mut cwd = format_single(
        item,
        requested_cwd,
        client,
        target_session,
        ::core::ptr::null_mut(),
        ::core::ptr::null_mut(),
    );
    if *cwd != '/' as ::core::ffi::c_char {
        let mut absolute = ::core::ptr::null_mut();
        xasprintf(
            &raw mut absolute,
            b"%s%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            server_client_get_cwd(client, target_session),
            if *cwd != '\0' as ::core::ffi::c_char {
                b"/\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
            cwd,
        );
        free(cwd.cast());
        cwd = absolute;
    }
    let owned = CStr::from_ptr(cwd).to_owned();
    free(cwd.cast());
    Some(owned)
}

unsafe fn respawn_snapshot_client_path(environment: *mut environ, item: *mut cmdq_item) {
    let client = cmdq_get_client(item);
    if client.is_null() || !(*client).session.is_null() {
        return;
    }
    let Some(entry) = environment::find_entry(
        (*client).environ,
        b"PATH\0".as_ptr() as *const ::core::ffi::c_char,
    ) else {
        return;
    };
    let value = match entry.value() {
        EnvironmentValue::Cleared => ::core::ptr::null(),
        EnvironmentValue::Value(value) => value,
    };
    environment::set_value(
        environment,
        b"PATH\0".as_ptr() as *const ::core::ffi::c_char,
        value,
        false,
    );
}

pub(crate) unsafe fn prepare_respawn_request(
    item: *mut cmdq_item,
    session: *mut session,
    winlink: *mut winlink,
    target_pane: *mut window_pane,
    argc: ::core::ffi::c_int,
    argv: *mut *mut ::core::ffi::c_char,
    environment: *mut environ,
    requested_cwd: *const ::core::ffi::c_char,
    flags: ::core::ffi::c_int,
    target: RespawnTarget,
) -> Result<OwnedRespawnRequest, *mut ::core::ffi::c_char> {
    let window = (*winlink).window;
    let pane = match target {
        RespawnTarget::Pane => {
            let pane = target_pane;
            if (*pane).fd != -1 && flags & SPAWN_KILL == 0 {
                let mut index = 0;
                let mut cause = ::core::ptr::null_mut();
                window_pane_index(pane, &raw mut index);
                xasprintf(
                    &raw mut cause,
                    b"pane %s:%d.%u still active\0".as_ptr() as *const ::core::ffi::c_char,
                    (*session).name,
                    (*winlink).idx,
                    index,
                );
                return Err(cause);
            }
            Some(
                (*pane)
                    .key
                    .expect("registered respawn pane must have a key"),
            )
        }
        RespawnTarget::Window => {
            if flags & SPAWN_KILL == 0 {
                let mut pane = (*window).panes.tqh_first;
                while !pane.is_null() {
                    if (*pane).fd != -1 {
                        let mut cause = ::core::ptr::null_mut();
                        xasprintf(
                            &raw mut cause,
                            b"window %s:%d still active\0".as_ptr() as *const ::core::ffi::c_char,
                            (*session).name,
                            (*winlink).idx,
                        );
                        return Err(cause);
                    }
                    pane = (*pane).entry.tqe_next;
                }
            }
            None
        }
    };

    let cwd = respawn_snapshot_cwd(item, requested_cwd);
    respawn_snapshot_client_path(environment, item);
    let model = (*window)
        .model
        .expect("registered respawn window must have a model owner");
    let session_key = (*session)
        .key
        .expect("registered respawn session must have a key");
    let window_key = (*window)
        .key
        .expect("registered respawn window must have a key");
    session_add_ref(
        session,
        b"respawn request\0".as_ptr() as *const ::core::ffi::c_char,
    );
    window_add_ref(
        window,
        b"respawn request\0".as_ptr() as *const ::core::ffi::c_char,
    );

    let request = OwnedRespawnRequest {
        item,
        pins: RespawnModelPins {
            model,
            session: session_key,
            window: window_key,
        },
        session: session_key,
        window: window_key,
        pane,
        window_index: (*winlink).idx,
        argv: OwnedRespawnArgv { argc, argv },
        environment: OwnedRespawnEnvironment(environment),
        cwd,
        flags,
    };
    Ok(request)
}

unsafe fn respawn_target_pointers(
    request: &OwnedRespawnRequest,
) -> Option<(*mut session, *mut winlink, *mut window_pane)> {
    let model = request.pins.model;
    let (session, window, pane) = model.with_registry(|registry| {
        let session = registry.session_mut(request.session)? as *mut session;
        let window = registry.window_mut(request.window)? as *mut window;
        let pane = match request.pane {
            Some(key) => registry.pane_mut(key)? as *mut window_pane,
            None => ::core::ptr::null_mut(),
        };
        Some((session, window, pane))
    })?;
    let winlink = winlink_find_by_index(&raw mut (*session).windows, request.window_index);
    if winlink.is_null()
        || (*winlink).window_key != Some(request.window)
        || (*winlink).window != window
    {
        return None;
    }
    Some((session, winlink, pane))
}

unsafe fn run_respawn_request(request: &OwnedRespawnRequest) -> cmd_retval {
    let item = request.item;
    let mut retval = cmd_retval::CMD_RETURN_ERROR;
    let mut cause = ::core::ptr::null_mut();

    if let Some((session, winlink, pane)) = respawn_target_pointers(&request) {
        let mut context = spawn_context {
            item: ::core::ptr::null_mut(),
            s: session,
            wl: winlink,
            tc: ::core::ptr::null_mut(),
            wp0: pane,
            lc: ::core::ptr::null_mut(),
            name: ::core::ptr::null(),
            argv: request.argv.argv,
            argc: request.argv.argc,
            environ: request.environment.0,
            idx: -1,
            cwd: request
                .cwd
                .as_ref()
                .map_or(::core::ptr::null(), |cwd| cwd.as_ptr()),
            flags: request.flags,
        };
        let succeeded = if request.pane.is_some() {
            let spawned = spawn_pane(&raw mut context, &raw mut cause);
            if !spawned.is_null() {
                (*spawned).flags |= 0x1;
                server_redraw_window_borders((*spawned).window);
                server_status_window((*spawned).window);
                true
            } else {
                false
            }
        } else {
            let spawned = spawn_window(&raw mut context, &raw mut cause);
            if !spawned.is_null() {
                server_redraw_window((*spawned).window);
                true
            } else {
                false
            }
        };
        if succeeded {
            retval = cmd_retval::CMD_RETURN_NORMAL;
        }
    } else {
        cause = xstrdup(b"target no longer exists\0".as_ptr() as *const ::core::ffi::c_char);
    }

    if retval.0 == cmd_retval::CMD_RETURN_ERROR.0 {
        cmdq_error(
            item,
            if request.pane.is_some() {
                b"respawn pane failed: %s\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"respawn window failed: %s\0".as_ptr() as *const ::core::ffi::c_char
            },
            cause,
        );
    }
    free(cause.cast());
    retval
}

pub(crate) unsafe fn commit_respawn_request_now(request: OwnedRespawnRequest) -> cmd_retval {
    let retval = run_respawn_request(&request);
    drop(request);
    retval
}

pub(crate) unsafe fn commit_respawn_request(
    request: OwnedRespawnRequest,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    let retval = run_respawn_request(&request);
    drop(request);
    cmdq_complete_pending(item, retval, io)
}

pub(crate) unsafe fn cancel_respawn_request(
    request: OwnedRespawnRequest,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    cmdq_error(
        item,
        if request.pane.is_some() {
            b"respawn pane failed: target no longer exists\0".as_ptr() as *const ::core::ffi::c_char
        } else {
            b"respawn window failed: target no longer exists\0".as_ptr()
                as *const ::core::ffi::c_char
        },
    );
    drop(request);
    cmdq_complete_pending(item, cmd_retval::CMD_RETURN_ERROR, io)
}

unsafe extern "C" fn spawn_log(mut from: *const ::core::ffi::c_char, mut sc: *mut spawn_context) {
    let mut s: *mut session = (*sc).s;
    let mut wl: *mut winlink = (*sc).wl;
    let mut wp0: *mut window_pane = (*sc).wp0;
    let mut name: *const ::core::ffi::c_char = if (*sc).name.is_null() {
        b"none\0".as_ptr() as *const ::core::ffi::c_char
    } else {
        (*sc).name
    };
    let mut tmp: [::core::ffi::c_char; 128] = [0; 128];
    log_debug(
        b"%s: name=%s, flags=%#x\0".as_ptr() as *const ::core::ffi::c_char,
        from,
        name,
        (*sc).flags,
    );
    if !wl.is_null() && !wp0.is_null() {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=%d wp0=%%%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*wl).idx,
            (*wp0).id.get(),
        );
    } else if !wl.is_null() {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=%d wp0=none\0".as_ptr() as *const ::core::ffi::c_char,
            (*wl).idx,
        );
    } else if !wp0.is_null() {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=none wp0=%%%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp0).id.get(),
        );
    } else {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=none wp0=none\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    log_debug(
        b"%s: s=$%u %s idx=%d\0".as_ptr() as *const ::core::ffi::c_char,
        from,
        (*s).id.get(),
        &raw mut tmp as *mut ::core::ffi::c_char,
        (*sc).idx,
    );
}
unsafe extern "C" fn spawn_fire_pane_created(mut sc: *mut spawn_context, mut wp: *mut window_pane) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cwd: *const ::core::ffi::c_char = (*wp).cwd;
    ep = event_payload_create();
    cmd_find_from_winlink_pane(&raw mut fs, (*sc).wl, wp, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_session(
        ep,
        b"session\0".as_ptr() as *const ::core::ffi::c_char,
        (*sc).s,
    );
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).window,
    );
    event_payload_set_int(
        ep,
        b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
        (*(*sc).wl).idx,
    );
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    if (*wp).argc != 0 as ::core::ffi::c_int {
        cmd = cmd_stringify_argv((*wp).argc, (*wp).argv);
    }
    if !cmd.is_null() && *cmd as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        event_payload_set_string(
            ep,
            b"pane_command\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            cmd,
        );
    } else if !(*wp).shell.is_null() {
        event_payload_set_string(
            ep,
            b"pane_command\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp).shell,
        );
    }
    free(cmd as *mut ::core::ffi::c_void);
    if !cwd.is_null() {
        event_payload_set_string(
            ep,
            b"pane_current_path\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            cwd,
        );
    }
    if (*sc).flags & SPAWN_EMPTY != 0 {
        event_payload_set_int(
            ep,
            b"created_empty\0".as_ptr() as *const ::core::ffi::c_char,
            1 as ::core::ffi::c_int,
        );
    } else {
        event_payload_set_int(
            ep,
            b"created_empty\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
        );
    }
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        event_payload_set_int(
            ep,
            b"created_respawn\0".as_ptr() as *const ::core::ffi::c_char,
            1 as ::core::ffi::c_int,
        );
    } else {
        event_payload_set_int(
            ep,
            b"created_respawn\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
        );
    }
    events_fire(b"pane-created\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_window(
    mut sc: *mut spawn_context,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut winlink {
    let mut s: *mut session = (*sc).s;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut idx: ::core::ffi::c_int = (*sc).idx;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut xpixel: u_int = 0;
    let mut ypixel: u_int = 0;
    spawn_log(b"spawn_window\0".as_ptr() as *const ::core::ffi::c_char, sc);
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        w = (*(*sc).wl).window;
        if !(*sc).flags & SPAWN_KILL != 0 {
            wp = (*w).panes.tqh_first;
            while !wp.is_null() {
                if (*wp).fd != -1 as ::core::ffi::c_int {
                    break;
                }
                wp = (*wp).entry.tqe_next;
            }
            if !wp.is_null() {
                xasprintf(
                    cause,
                    b"window %s:%d still active\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name,
                    (*(*sc).wl).idx,
                );
                return ::core::ptr::null_mut::<winlink>();
            }
        }
        wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            if !(*wp).endpoint.get().is_null() || !(*wp).pipe_endpoint.get().is_null() {
                xasprintf(
                    cause,
                    b"window %s:%d close pending\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name,
                    (*(*sc).wl).idx,
                );
                return ::core::ptr::null_mut::<winlink>();
            }
            wp = (*wp).entry.tqe_next;
        }
        (*sc).wp0 = (*w).panes.tqh_first;
        if !(*(*sc).wp0).entry.tqe_next.is_null() {
            (*(*(*sc).wp0).entry.tqe_next).entry.tqe_prev = (*(*sc).wp0).entry.tqe_prev;
        } else {
            (*w).panes.tqh_last = (*(*sc).wp0).entry.tqe_prev;
        }
        *(*(*sc).wp0).entry.tqe_prev = (*(*sc).wp0).entry.tqe_next;
        layout_free(w, 0 as ::core::ffi::c_int);
        window_destroy_panes(w);
        (*(*sc).wp0).entry.tqe_next = (*w).panes.tqh_first;
        if !(*(*sc).wp0).entry.tqe_next.is_null() {
            (*(*w).panes.tqh_first).entry.tqe_prev = &raw mut (*(*sc).wp0).entry.tqe_next;
        } else {
            (*w).panes.tqh_last = &raw mut (*(*sc).wp0).entry.tqe_next;
        }
        (*w).panes.tqh_first = (*sc).wp0;
        (*(*sc).wp0).entry.tqe_prev = &raw mut (*w).panes.tqh_first;
        window_pane_resize((*sc).wp0, (*w).sx, (*w).sy);
        layout_init(w, (*sc).wp0);
        (*w).active = ::core::ptr::null_mut::<window_pane>();
        window_set_active_pane(w, (*sc).wp0, 0 as ::core::ffi::c_int);
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 && idx != -1 as ::core::ffi::c_int {
        wl = winlink_find_by_index(&raw mut (*s).windows, idx);
        if !wl.is_null() && !(*sc).flags & SPAWN_KILL != 0 {
            xasprintf(
                cause,
                b"index %d in use\0".as_ptr() as *const ::core::ffi::c_char,
                idx,
            );
            return ::core::ptr::null_mut::<winlink>();
        }
        if !wl.is_null() {
            (*wl).flags &= !WINLINK_ALERTFLAGS;
            events_fire_winlink(
                b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char,
                wl,
            );
            winlink_stack_remove(&raw mut (*s).lastw, wl);
            winlink_remove(&raw mut (*s).windows, wl);
            if (*s).curw == wl {
                (*s).curw = ::core::ptr::null_mut::<winlink>();
                (*sc).flags &= !SPAWN_DETACHED;
            }
        }
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        if idx == -1 as ::core::ffi::c_int {
            idx = (-1 as ::core::ffi::c_longlong
                - options_get_number(
                    (*s).options,
                    b"base-index\0".as_ptr() as *const ::core::ffi::c_char,
                )) as ::core::ffi::c_int;
        }
        (*sc).wl = winlink_add(&raw mut (*s).windows, idx);
        if (*sc).wl.is_null() {
            xasprintf(
                cause,
                b"couldn't add window %d\0".as_ptr() as *const ::core::ffi::c_char,
                idx,
            );
            return ::core::ptr::null_mut::<winlink>();
        }
        default_window_size(
            (*sc).tc,
            s,
            ::core::ptr::null_mut::<window>(),
            &raw mut sx,
            &raw mut sy,
            &raw mut xpixel,
            &raw mut ypixel,
            -1 as ::core::ffi::c_int,
        );
        w = window_create(
            (*s).model
                .expect("registered session must have a model owner"),
            sx,
            sy,
            xpixel,
            ypixel,
        );
        if w.is_null() {
            winlink_remove(&raw mut (*s).windows, (*sc).wl);
            xasprintf(
                cause,
                b"couldn't create window %d\0".as_ptr() as *const ::core::ffi::c_char,
                idx,
            );
            return ::core::ptr::null_mut::<winlink>();
        }
        if (*s).curw.is_null() {
            (*s).curw = (*sc).wl;
        }
        (*(*sc).wl).session = s as *mut session;
        (*w).latest = (*sc).tc as *mut ::core::ffi::c_void;
        winlink_set_window((*sc).wl, w);
    } else {
        w = ::core::ptr::null_mut::<window>();
    }
    (*sc).flags |= SPAWN_NONOTIFY;
    wp = spawn_pane(sc, cause);
    if wp.is_null() {
        if !(*sc).flags & SPAWN_RESPAWN != 0 {
            winlink_remove(&raw mut (*s).windows, (*sc).wl);
        }
        return ::core::ptr::null_mut::<winlink>();
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        free((*w).name as *mut ::core::ffi::c_void);
        if (*sc).name.is_null() {
            (*w).name = default_window_name(w);
        } else {
            (*w).name = xstrdup((*sc).name);
            options_set_number(
                (*w).options,
                b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
                0 as ::core::ffi::c_longlong,
            );
        }
        window_set_fill_cells(w);
    }
    if !(*sc).flags & SPAWN_DETACHED != 0 {
        session_select(s, (*(*sc).wl).idx);
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        events_fire_window(
            b"window-created\0".as_ptr() as *const ::core::ffi::c_char,
            w,
        );
        events_fire_winlink(
            b"window-linked\0".as_ptr() as *const ::core::ffi::c_char,
            (*sc).wl,
        );
    }
    session_group_synchronize_from(s);
    return (*sc).wl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_pane(
    mut sc: *mut spawn_context,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut window_pane {
    let mut item: *mut cmdq_item = (*sc).item;
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = (*sc).s;
    let mut ts: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window = (*(*sc).wl).window;
    let mut new_wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut child: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut argv: *mut *mut ::core::ffi::c_char =
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cwd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut new_cwd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut path: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut cmd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut tmp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut home: *const ::core::ffi::c_char = find_home();
    let mut actual_cwd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut argc: ::core::ffi::c_int = 0;
    let mut idx: u_int = 0;
    let mut hlimit: u_int = 0;
    let mut ws: winsize = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let mut set: sigset_t = sigset_t { __val: [0; 16] };
    let mut oldset: sigset_t = sigset_t { __val: [0; 16] };
    if !item.is_null() {
        ts = (*cmdq_get_target(item)).s;
        c = cmdq_get_client(item);
    } else {
        ts = s;
        c = (*sc).tc;
    }
    spawn_log(b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char, sc);
    if (*sc).flags & SPAWN_MODAL != 0 {
        if !(*sc).flags & SPAWN_FLOATING != 0 {
            xasprintf(
                cause,
                b"modal pane must be floating\0".as_ptr() as *const ::core::ffi::c_char,
            );
            return ::core::ptr::null_mut::<window_pane>();
        }
        if !(*w).modal.is_null() {
            xasprintf(
                cause,
                b"window already has a modal pane\0".as_ptr() as *const ::core::ffi::c_char,
            );
            return ::core::ptr::null_mut::<window_pane>();
        }
    }
    if !(*sc).cwd.is_null() {
        if !item.is_null() {
            cwd = format_single(
                item,
                (*sc).cwd,
                c,
                ts,
                ::core::ptr::null_mut::<winlink>(),
                ::core::ptr::null_mut::<window_pane>(),
            );
        } else {
            cwd = xstrdup((*sc).cwd);
        }
        if *cwd as ::core::ffi::c_int != '/' as ::core::ffi::c_int {
            xasprintf(
                &raw mut new_cwd,
                b"%s%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                server_client_get_cwd(c, ts),
                if *cwd as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                    b"/\0".as_ptr() as *const ::core::ffi::c_char
                } else {
                    b"\0".as_ptr() as *const ::core::ffi::c_char
                },
                cwd,
            );
            free(cwd as *mut ::core::ffi::c_void);
            cwd = new_cwd;
        }
    } else if !(*sc).flags & SPAWN_RESPAWN != 0 {
        cwd = xstrdup(server_client_get_cwd(c, ts));
    } else {
        cwd = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    hlimit = options_get_number(
        (*s).options,
        b"history-limit\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        if (*(*sc).wp0).fd != -1 as ::core::ffi::c_int && !(*sc).flags & SPAWN_KILL != 0 {
            window_pane_index((*sc).wp0, &raw mut idx);
            xasprintf(
                cause,
                b"pane %s:%d.%u still active\0".as_ptr() as *const ::core::ffi::c_char,
                (*s).name,
                (*(*sc).wl).idx,
                idx,
            );
            free(cwd as *mut ::core::ffi::c_void);
            return ::core::ptr::null_mut::<window_pane>();
        }
        if !(*(*sc).wp0).endpoint.get().is_null() || !(*(*sc).wp0).pipe_endpoint.get().is_null() {
            xasprintf(
                cause,
                b"pane %s:%d.%u close pending\0".as_ptr() as *const ::core::ffi::c_char,
                (*s).name,
                (*(*sc).wl).idx,
                idx,
            );
            free(cwd as *mut ::core::ffi::c_void);
            return ::core::ptr::null_mut::<window_pane>();
        }
        window_pane_reset_mode_all((*sc).wp0);
        screen_reinit(&raw mut (*(*sc).wp0).base, 0 as ::core::ffi::c_int);
        if !(*(*sc).wp0).ictx.is_null() {
            input_free((*(*sc).wp0).ictx);
            (*(*sc).wp0).ictx = ::core::ptr::null_mut::<input_ctx>();
        }
        (*(*sc).wp0).offset.used = 0 as size_t;
        (*(*sc).wp0).base_offset = 0 as size_t;
        (*(*sc).wp0).pipe_offset.used = 0 as size_t;
        r#loop = clients.tqh_first;
        while !r#loop.is_null() {
            if (*r#loop).flags & CLIENT_CONTROL as uint64_t != 0 {
                control_reset_pane(r#loop, (*sc).wp0);
            }
            r#loop = (*r#loop).entry.tqe_next;
        }
        new_wp = (*sc).wp0;
        (*new_wp).flags &= !(PANE_STATUSREADY | PANE_STATUSDRAWN);
    } else {
        if (*sc).lc.is_null() {
            new_wp = window_add_pane(
                w,
                ::core::ptr::null_mut::<window_pane>(),
                hlimit,
                (*sc).flags,
            );
            layout_init(w, new_wp);
        } else {
            new_wp = window_add_pane(w, (*sc).wp0, hlimit, (*sc).flags);
            if (*sc).flags & SPAWN_ZOOM != 0 {
                layout_assign_pane((*sc).lc, new_wp, 1 as ::core::ffi::c_int);
            } else {
                layout_assign_pane((*sc).lc, new_wp, 0 as ::core::ffi::c_int);
            }
        }
        if (*sc).flags & SPAWN_FLOATING != 0 {
            (*(*new_wp).layout_cell).flags |= LAYOUT_CELL_FLOATING;
        }
        if (*sc).flags & SPAWN_FLOATOVERZOOM != 0 {
            (*new_wp).flags |= PANE_FLOATOVERZOOM;
        }
        if (*w).flags & WINDOW_ZOOMED != 0 {
            (*new_wp).saved_layout_cell = (*new_wp).layout_cell as *mut layout_cell;
        }
    }
    if (*sc).argc == 0 as ::core::ffi::c_int && !(*sc).flags & SPAWN_RESPAWN != 0 {
        cmd = options_get_string(
            (*s).options,
            b"default-command\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if !cmd.is_null() && *cmd as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            argc = 1 as ::core::ffi::c_int;
            argv = &raw mut cmd as *mut *mut ::core::ffi::c_char;
        } else {
            argc = 0 as ::core::ffi::c_int;
            argv = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
        }
    } else {
        argc = (*sc).argc;
        argv = (*sc).argv;
    }
    if !cwd.is_null() {
        free((*new_wp).cwd as *mut ::core::ffi::c_void);
        (*new_wp).cwd = cwd;
    }
    if argc > 0 as ::core::ffi::c_int {
        cmd_free_argv((*new_wp).argc, (*new_wp).argv);
        (*new_wp).argc = argc;
        (*new_wp).argv = cmd_copy_argv(argc, argv);
    }
    child = environ_for_session(s, 0 as ::core::ffi::c_int);
    if !(*sc).environ.is_null() {
        environment::environ_copy((*sc).environ, child);
    }
    environment::environ_set(
        child,
        b"TMUX_PANE\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
        b"%%%u\0".as_ptr() as *const ::core::ffi::c_char,
        (*new_wp).id.get(),
    );
    if !c.is_null() && (*c).session.is_null() {
        if let Some(ee) = environment::find_entry(
            (*c).environ,
            b"PATH\0".as_ptr() as *const ::core::ffi::c_char,
        ) {
            let value = match ee.value() {
                EnvironmentValue::Cleared => ::core::ptr::null(),
                EnvironmentValue::Value(value) => value,
            };
            environment::set_value(
                child,
                b"PATH\0".as_ptr() as *const ::core::ffi::c_char,
                value,
                false,
            );
        }
    }
    if environment::find_entry(child, b"PATH\0".as_ptr() as *const ::core::ffi::c_char).is_none() {
        environment::set_value(
            child,
            b"PATH\0".as_ptr() as *const ::core::ffi::c_char,
            _PATH_DEFPATH.as_ptr(),
            false,
        );
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        tmp = options_get_string(
            (*s).options,
            b"default-shell\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if checkshell(tmp) == 0 {
            tmp = _PATH_BSHELL.as_ptr();
        }
        free((*new_wp).shell as *mut ::core::ffi::c_void);
        (*new_wp).shell = xstrdup(tmp);
    }
    environment::set_value(
        child,
        b"SHELL\0".as_ptr() as *const ::core::ffi::c_char,
        (*new_wp).shell,
        false,
    );
    log_debug(
        b"%s: shell=%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char,
        (*new_wp).shell,
    );
    if (*new_wp).argc != 0 as ::core::ffi::c_int {
        cp = cmd_stringify_argv((*new_wp).argc, (*new_wp).argv);
        log_debug(
            b"%s: cmd=%s\0".as_ptr() as *const ::core::ffi::c_char,
            b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char,
            cp,
        );
        free(cp as *mut ::core::ffi::c_void);
    }
    log_debug(
        b"%s: cwd=%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char,
        (*new_wp).cwd,
    );
    cmd_log_argv(
        (*new_wp).argc,
        (*new_wp).argv,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char,
    );
    environment::environ_log(
        child,
        b"%s: environment \0".as_ptr() as *const ::core::ffi::c_char,
        b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char,
    );
    memset(
        &raw mut ws as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<winsize>(),
    );
    ws.ws_col = (*(*new_wp).base.grid).sx as ::core::ffi::c_ushort;
    ws.ws_row = (*(*new_wp).base.grid).sy as ::core::ffi::c_ushort;
    ws.ws_xpixel = (*w).xpixel.wrapping_mul(ws.ws_col as u_int) as ::core::ffi::c_ushort;
    ws.ws_ypixel = (*w).ypixel.wrapping_mul(ws.ws_row as u_int) as ::core::ffi::c_ushort;
    sigfillset(&raw mut set);
    sigprocmask(SIG_BLOCK, &raw mut set, &raw mut oldset);
    if (*sc).flags & SPAWN_EMPTY != 0 {
        (*new_wp).flags |= PANE_EMPTY;
        (*new_wp).base.mode &= !MODE_CURSOR;
        (*new_wp).base.mode |= MODE_CRLF;
    } else {
        (*new_wp).flags &= !PANE_EMPTY;
        let prepared_environment = PreparedEnvironment::prepare(child).ok();
        let prepared_argv0 = if (*new_wp).argc == 0 {
            PreparedShellArgv0::prepare((*new_wp).shell, true).ok()
        } else if (*new_wp).argc == 1 {
            PreparedShellArgv0::prepare((*new_wp).shell, false).ok()
        } else {
            None
        };
        let argv0_view = if (*new_wp).argc == 0 || (*new_wp).argc == 1 {
            prepared_argv0
                .as_ref()
                .map(PreparedShellArgv0::child_view)
                .unwrap_or_else(|| ChildCString::failed((*new_wp).shell))
        } else {
            ChildCString::borrowed(::core::ptr::null())
        };
        let command = if (*new_wp).argc == 1 {
            *(*new_wp).argv
        } else {
            ::core::ptr::null_mut()
        };
        let mut shell_argv = [
            argv0_view.pointer().cast_mut(),
            c"-c".as_ptr().cast_mut(),
            command,
        ];
        let prepared_argv = if (*new_wp).argc == 0 {
            PreparedArgv::prepare(1, shell_argv.as_mut_ptr()).ok()
        } else if (*new_wp).argc == 1 {
            PreparedArgv::prepare(
                shell_argv.len() as ::core::ffi::c_int,
                shell_argv.as_mut_ptr(),
            )
            .ok()
        } else {
            PreparedArgv::prepare((*new_wp).argc, (*new_wp).argv).ok()
        };
        let argv_view = prepared_argv
            .as_ref()
            .map(PreparedArgv::child_view)
            .unwrap_or_else(ChildArgv::failed);
        let session_cc = if (*s).tio.is_null() {
            None
        } else {
            Some((*(*s).tio).c_cc)
        };
        let key = options_get_number(
            global_options,
            b"backspace\0".as_ptr() as *const ::core::ffi::c_char,
        ) as key_code;
        let backspace = if key >= 0x7f as key_code {
            0x7f as cc_t
        } else {
            key as cc_t
        };
        let signal_state = ExecSignalState::prepare(oldset);
        if !getcwd(
            &raw mut path as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 4096]>(),
        )
        .is_null()
        {
            if chdir((*new_wp).cwd) == 0 as ::core::ffi::c_int {
                actual_cwd = (*new_wp).cwd;
            } else if !home.is_null() && chdir(home) == 0 as ::core::ffi::c_int {
                actual_cwd = home;
            } else if chdir(b"/\0".as_ptr() as *const ::core::ffi::c_char)
                == 0 as ::core::ffi::c_int
            {
                actual_cwd = b"/\0".as_ptr() as *const ::core::ffi::c_char;
            }
        }
        let prepared_environment_variant = prepared_environment.as_ref().and_then(|environment| {
            let pwd = if actual_cwd.is_null() {
                PwdMode::Preserve
            } else {
                PwdMode::Set(actual_cwd)
            };
            environment.variant(pwd).ok()
        });
        let environment_view = prepared_environment_variant
            .as_ref()
            .map(|environment| environment.child_view())
            .unwrap_or_else(ChildEnvp::failed);
        let exec_program = if (*new_wp).argc == 0 || (*new_wp).argc == 1 {
            Some(CStr::from_ptr((*new_wp).shell))
        } else if argv_view.prep_failed()
            || argv_view.pointers().is_null()
            || (*argv_view.pointers()).is_null()
        {
            None
        } else {
            Some(CStr::from_ptr(*argv_view.pointers()))
        };
        let prepared_path = exec_program
            .and_then(|program| PreparedExec::prepare_path_for(program, environment_view).ok());
        let shell_fallback = CStr::from_ptr(_PATH_BSHELL.as_ptr());
        let prepared_exec = prepared_path.as_ref().and_then(|path| {
            PreparedExec::prepare(argv_view, environment_view, path, shell_fallback).ok()
        });
        let pane_spawn_data = PaneSpawnData {
            exec: prepared_exec
                .as_ref()
                .map(ChildExec::borrowed)
                .unwrap_or_else(ChildExec::failed),
            session_cc,
            backspace,
            signal_state,
        };
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::spawn__start!(|| crate::runtime::trace::SPAWN_PANE);
        (*new_wp).pid = fdforkpty(
            ptm_fd,
            &raw mut (*new_wp).fd,
            &raw mut (*new_wp).tty as *mut ::core::ffi::c_char,
            ::core::ptr::null_mut::<termios>(),
            &raw mut ws,
        );
        if (*new_wp).pid == -1 as ::core::ffi::c_int {
            let spawn_error = *__errno_location();
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PANE,
                -1,
                spawn_error,
            ));
            xasprintf(
                cause,
                b"fork failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
                strerror(spawn_error),
            );
            (*new_wp).fd = -1 as ::core::ffi::c_int;
            if !(*sc).flags & SPAWN_RESPAWN != 0 {
                server_client_remove_pane(new_wp);
                layout_close_pane(new_wp);
                window_remove_pane(w, new_wp);
            }
            sigprocmask(
                SIG_SETMASK,
                &raw mut oldset,
                ::core::ptr::null_mut::<sigset_t>(),
            );
            environment::environ_free(child);
            return ::core::ptr::null_mut::<window_pane>();
        }
        if (*new_wp).pid != 0 as ::core::ffi::c_int {
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PANE,
                (*new_wp).pid,
                0,
            ));
            if !actual_cwd.is_null()
                && chdir(&raw mut path as *mut ::core::ffi::c_char) != 0 as ::core::ffi::c_int
                && (home.is_null() || chdir(home) != 0 as ::core::ffi::c_int)
            {
                chdir(b"/\0".as_ptr() as *const ::core::ffi::c_char);
            }
        } else {
            pane_child_exec(&pane_spawn_data);
        }
    }
    (*new_wp).flags &= !PANE_EXITED;
    sigprocmask(
        SIG_SETMASK,
        &raw mut oldset,
        ::core::ptr::null_mut::<sigset_t>(),
    );
    window_pane_set_event(new_wp);
    environment::environ_free(child);
    spawn_fire_pane_created(sc, new_wp);
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        return new_wp;
    }
    if (*sc).flags & SPAWN_MODAL != 0 {
        (*w).modal_last = (*w).active;
        (*w).modal = new_wp;
        window_redraw_active_switch(w, new_wp);
        if (*sc).flags & SPAWN_NONOTIFY != 0 {
            window_set_active_pane(w, new_wp, 0 as ::core::ffi::c_int);
        } else {
            window_set_active_pane(w, new_wp, 1 as ::core::ffi::c_int);
        }
    } else if (!(*sc).flags & SPAWN_DETACHED != 0 || (*w).active.is_null()) && (*w).modal.is_null()
    {
        if (*sc).flags & SPAWN_NONOTIFY != 0 {
            window_set_active_pane(w, new_wp, 0 as ::core::ffi::c_int);
        } else {
            window_set_active_pane(w, new_wp, 1 as ::core::ffi::c_int);
        }
    }
    if !(*sc).flags & SPAWN_NONOTIFY != 0 {
        events_fire_window(
            b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
            w,
        );
    }
    return new_wp;
}
unsafe extern "C" fn spawn_editor_free(mut es: *mut spawn_editor_state) {
    unlink((*es).path);
    free((*es).path as *mut ::core::ffi::c_void);
    free(es as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_cancel_editor(mut es: *mut spawn_editor_state) {
    if es.is_null() {
        return;
    }
    (*es).cb = None;
    (*es).arg = NULL;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_get_editor_pid(mut es: *mut spawn_editor_state) -> pid_t {
    if es.is_null() {
        return -1 as pid_t;
    }
    return (*es).pid;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_editor_finish(mut wp: *mut window_pane) {
    let mut es: *mut spawn_editor_state = (*wp).editor;
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut len: off_t = 0 as off_t;
    let mut status: ::core::ffi::c_int = 128 as ::core::ffi::c_int + SIGHUP;
    if es.is_null() {
        return;
    }
    (*wp).editor = ::core::ptr::null_mut::<spawn_editor_state>();
    if (*wp).flags & PANE_STATUSREADY != 0 {
        if (*wp).status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
            status = ((*wp).status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int;
        } else if (((*wp).status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int)
            as ::core::ffi::c_schar as ::core::ffi::c_int
            >> 1 as ::core::ffi::c_int
            > 0 as ::core::ffi::c_int
        {
            status = ((*wp).status & 0x7f as ::core::ffi::c_int) + 128 as ::core::ffi::c_int;
        }
    }
    if (*es).cb.is_none() {
        spawn_editor_free(es);
        return;
    }
    if status != 0 as ::core::ffi::c_int {
        (*es).cb.expect("non-null function pointer")(
            ::core::ptr::null_mut::<::core::ffi::c_char>(),
            0 as size_t,
            (*es).arg,
        );
        spawn_editor_free(es);
        return;
    }
    f = fopen((*es).path, b"r\0".as_ptr() as *const ::core::ffi::c_char);
    if !f.is_null() {
        if fseeko(f, 0 as __off_t, SEEK_END) == 0 as ::core::ffi::c_int {
            len = ftello(f) as off_t;
            if len > 0 as off_t && len as uintmax_t <= SIZE_MAX as uintmax_t {
                if fseeko(f, 0 as __off_t, SEEK_SET) == 0 as ::core::ffi::c_int {
                    buf = malloc(len as size_t) as *mut ::core::ffi::c_char;
                    if !buf.is_null()
                        && fread(
                            buf as *mut ::core::ffi::c_void,
                            len as size_t,
                            1 as size_t,
                            f,
                        ) != 1usize
                    {
                        free(buf as *mut ::core::ffi::c_void);
                        buf = ::core::ptr::null_mut::<::core::ffi::c_char>();
                        len = 0 as off_t;
                    }
                }
            } else {
                len = 0 as off_t;
            }
        }
        fclose(f);
    }
    (*es).cb.expect("non-null function pointer")(buf, len as size_t, (*es).arg);
    spawn_editor_free(es);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_editor(
    mut c: *mut client,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut cb: spawn_finish_edit_cb,
    mut arg: *mut ::core::ffi::c_void,
) -> *mut spawn_editor_state {
    let mut es: *mut spawn_editor_state = ::core::ptr::null_mut::<spawn_editor_state>();
    let mut sc: spawn_context = spawn_context {
        item: ::core::ptr::null_mut::<cmdq_item>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        tc: ::core::ptr::null_mut::<client>(),
        wp0: ::core::ptr::null_mut::<window_pane>(),
        lc: ::core::ptr::null_mut::<layout_cell>(),
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        argv: ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        argc: 0,
        environ: ::core::ptr::null_mut::<environ>(),
        idx: 0,
        cwd: ::core::ptr::null::<::core::ffi::c_char>(),
        flags: 0,
    };
    let mut s: *mut session = (*c).session;
    let mut wl: *mut winlink = (*s).curw;
    let mut w: *mut window = (*wl).window;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lg: layout_geometry = layout_geometry {
        sx: 0,
        sy: 0,
        xoff: 0,
        yoff: 0,
    };
    let mut env: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut path: [::core::ffi::c_char; 19] =
        ::core::mem::transmute::<[u8; 19], [::core::ffi::c_char; 19]>(*b"/tmp/tmux.XXXXXXXX\0");
    let mut editor: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut fd: ::core::ffi::c_int = 0;
    if !(*w).modal.is_null() {
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
    editor = options_get_string(
        global_options,
        b"editor\0".as_ptr() as *const ::core::ffi::c_char,
    );
    fd = mkstemp(&raw mut path as *mut ::core::ffi::c_char);
    if fd == -1 as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
    f = fdopen(fd, b"w\0".as_ptr() as *const ::core::ffi::c_char);
    if f.is_null() {
        close(fd);
        unlink(&raw mut path as *mut ::core::ffi::c_char);
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
    if fwrite(buf as *const ::core::ffi::c_void, len, 1 as size_t, f) != 1usize {
        fclose(f);
        unlink(&raw mut path as *mut ::core::ffi::c_char);
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
    fclose(f);
    es = xcalloc(1 as size_t, ::core::mem::size_of::<spawn_editor_state>())
        as *mut spawn_editor_state;
    (*es).path = xstrdup(&raw mut path as *mut ::core::ffi::c_char);
    (*es).cb = cb;
    (*es).arg = arg;
    lg.sx = (*w).sx.wrapping_mul(9 as u_int).wrapping_div(10 as u_int);
    lg.sy = (*w).sy.wrapping_mul(9 as u_int).wrapping_div(10 as u_int);
    lg.xoff = (*w)
        .sx
        .wrapping_div(2 as u_int)
        .wrapping_sub(lg.sx.wrapping_div(2 as u_int)) as ::core::ffi::c_int;
    lg.yoff = (*w)
        .sy
        .wrapping_div(2 as u_int)
        .wrapping_sub(lg.sy.wrapping_div(2 as u_int)) as ::core::ffi::c_int;
    window_push_zoom(w, 0 as ::core::ffi::c_int, 1 as ::core::ffi::c_int);
    lc = layout_floating_pane(w, ::core::ptr::null_mut::<window_pane>(), &raw mut lg);
    if lc.is_null() {
        window_pop_zoom(w);
        spawn_editor_free(es);
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
    xasprintf(
        &raw mut cmd,
        b"%s %s\0".as_ptr() as *const ::core::ffi::c_char,
        editor,
        &raw mut path as *mut ::core::ffi::c_char,
    );
    env = environment::environ_create();
    sc.s = s;
    sc.wl = wl;
    sc.tc = c;
    sc.wp0 = (*w).active;
    sc.lc = lc;
    sc.argc = 1 as ::core::ffi::c_int;
    sc.argv = &raw mut cmd;
    sc.environ = env;
    sc.idx = -1 as ::core::ffi::c_int;
    sc.cwd = _PATH_TMP.as_ptr();
    sc.flags = SPAWN_FLOATING | SPAWN_MODAL | SPAWN_FLOATOVERZOOM;
    wp = spawn_pane(&raw mut sc, &raw mut cause);
    free(cmd as *mut ::core::ffi::c_void);
    environment::environ_free(env);
    if wp.is_null() {
        free(cause as *mut ::core::ffi::c_void);
        window_pop_zoom(w);
        spawn_editor_free(es);
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
    window_pop_zoom(w);
    options_set_number(
        (*wp).options,
        b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_longlong,
    );
    (*es).pid = (*wp).pid;
    (*wp).editor = es as *mut spawn_editor_state;
    return es;
}
