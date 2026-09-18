pub use crate::src::command::arguments::{
    args, args_parse, args_type, args_value,
};
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::tty::tty;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::config::options::options;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, winlinks, window, window_pane};
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;


pub use crate::src::config::options::options_entry;

pub use crate::src::config::options::options_array_item;

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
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
    unsafe fn xvasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::VaList,
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    unsafe fn options_get_only(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *mut options_entry;
    unsafe fn options_array_first(_: *mut options_entry) -> *mut options_array_item;
    unsafe fn options_array_next(_: *mut options_array_item) -> *mut options_array_item;
    unsafe fn options_array_item_value(_: *mut options_array_item) -> *mut options_value;
    unsafe fn args_copy(
        _: *mut args,
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut args;
    unsafe fn args_free(_: *mut args);
    unsafe fn args_print(_: *mut args) -> *mut ::core::ffi::c_char;
    unsafe fn args_escape(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn winlink_find_by_window(_: *mut winlinks, _: *mut window) -> *mut winlink;
    unsafe fn window_find_by_id(_: u_int) -> *mut window;
    unsafe fn window_has_pane(_: *mut window, _: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_pane_find_by_id(_: u_int) -> *mut window_pane;
    unsafe fn session_find_by_id(_: u_int) -> *mut session;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
    static cmd_attach_session_entry: cmd_entry;
    static cmd_bind_key_entry: cmd_entry;
    static cmd_break_pane_entry: cmd_entry;
    static cmd_capture_pane_entry: cmd_entry;
    static cmd_choose_buffer_entry: cmd_entry;
    static cmd_choose_client_entry: cmd_entry;
    static cmd_choose_tree_entry: cmd_entry;
    static cmd_clear_history_entry: cmd_entry;
    static cmd_clear_prompt_history_entry: cmd_entry;
    static cmd_clock_mode_entry: cmd_entry;
    static cmd_command_prompt_entry: cmd_entry;
    static cmd_confirm_before_entry: cmd_entry;
    static cmd_copy_mode_entry: cmd_entry;
    static cmd_customize_mode_entry: cmd_entry;
    static cmd_delete_buffer_entry: cmd_entry;
    static cmd_detach_client_entry: cmd_entry;
    static cmd_display_menu_entry: cmd_entry;
    static cmd_display_message_entry: cmd_entry;
    static cmd_display_popup_entry: cmd_entry;
    static cmd_display_panes_entry: cmd_entry;
    static cmd_find_window_entry: cmd_entry;
    static cmd_has_session_entry: cmd_entry;
    static cmd_if_shell_entry: cmd_entry;
    static cmd_join_pane_entry: cmd_entry;
    static cmd_kill_pane_entry: cmd_entry;
    static cmd_kill_server_entry: cmd_entry;
    static cmd_kill_session_entry: cmd_entry;
    static cmd_kill_window_entry: cmd_entry;
    static cmd_last_pane_entry: cmd_entry;
    static cmd_last_window_entry: cmd_entry;
    static cmd_link_window_entry: cmd_entry;
    static cmd_list_buffers_entry: cmd_entry;
    static cmd_list_clients_entry: cmd_entry;
    static cmd_list_commands_entry: cmd_entry;
    static cmd_list_keys_entry: cmd_entry;
    static cmd_list_panes_entry: cmd_entry;
    static cmd_list_sessions_entry: cmd_entry;
    static cmd_list_windows_entry: cmd_entry;
    static cmd_load_buffer_entry: cmd_entry;
    static cmd_lock_client_entry: cmd_entry;
    static cmd_lock_server_entry: cmd_entry;
    static cmd_lock_session_entry: cmd_entry;
    static cmd_move_pane_entry: cmd_entry;
    static cmd_move_window_entry: cmd_entry;
    static cmd_new_pane_entry: cmd_entry;
    static cmd_new_session_entry: cmd_entry;
    static cmd_new_window_entry: cmd_entry;
    static cmd_next_layout_entry: cmd_entry;
    static cmd_next_window_entry: cmd_entry;
    static cmd_paste_buffer_entry: cmd_entry;
    static cmd_pipe_pane_entry: cmd_entry;
    static cmd_previous_layout_entry: cmd_entry;
    static cmd_previous_window_entry: cmd_entry;
    static cmd_refresh_client_entry: cmd_entry;
    static cmd_rename_session_entry: cmd_entry;
    static cmd_rename_window_entry: cmd_entry;
    static cmd_resize_pane_entry: cmd_entry;
    static cmd_resize_window_entry: cmd_entry;
    static cmd_respawn_pane_entry: cmd_entry;
    static cmd_respawn_window_entry: cmd_entry;
    static cmd_rotate_window_entry: cmd_entry;
    static cmd_run_shell_entry: cmd_entry;
    static cmd_save_buffer_entry: cmd_entry;
    static cmd_select_layout_entry: cmd_entry;
    static cmd_select_pane_entry: cmd_entry;
    static cmd_select_window_entry: cmd_entry;
    static cmd_send_keys_entry: cmd_entry;
    static cmd_send_prefix_entry: cmd_entry;
    static cmd_server_access_entry: cmd_entry;
    static cmd_set_buffer_entry: cmd_entry;
    static cmd_set_environment_entry: cmd_entry;
    static cmd_set_hook_entry: cmd_entry;
    static cmd_set_option_entry: cmd_entry;
    static cmd_set_window_option_entry: cmd_entry;
    static cmd_show_buffer_entry: cmd_entry;
    static cmd_show_environment_entry: cmd_entry;
    static cmd_show_hooks_entry: cmd_entry;
    static cmd_show_messages_entry: cmd_entry;
    static cmd_show_options_entry: cmd_entry;
    static cmd_show_prompt_history_entry: cmd_entry;
    static cmd_show_window_options_entry: cmd_entry;
    static cmd_source_file_entry: cmd_entry;
    static cmd_split_window_entry: cmd_entry;
    static cmd_start_server_entry: cmd_entry;
    static cmd_suspend_client_entry: cmd_entry;
    static cmd_swap_pane_entry: cmd_entry;
    static cmd_swap_window_entry: cmd_entry;
    static cmd_switch_client_entry: cmd_entry;
    static cmd_switch_mode_entry: cmd_entry;
    static cmd_unbind_key_entry: cmd_entry;
    static cmd_unlink_window_entry: cmd_entry;
    static cmd_wait_for_entry: cmd_entry;
}
use crate::src::platform::libc_bindings::{free, strchr, strcmp, strlcat, strlcpy, strlen, strncmp};
pub use crate::src::platform::libc_bindings::{
    size_t, SIZE_MAX,
    timeval, u_char, u_int, u_short,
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
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmds {
    pub tqh_first: *mut cmd,
    pub tqh_last: *mut *mut cmd,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd {
    pub entry: *const cmd_entry,
    pub args: *mut args,
    pub group: u_int,
    pub file: *mut ::core::ffi::c_char,
    pub line: u_int,
    pub parse_flags: ::core::ffi::c_int,
    pub qentry: C2Rust_Unnamed_33,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_33 {
    pub tqe_next: *mut cmd,
    pub tqe_prev: *mut *mut cmd,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_entry {
    pub name: *const ::core::ffi::c_char,
    pub alias: *const ::core::ffi::c_char,
    pub args: args_parse,
    pub usage: *const ::core::ffi::c_char,
    pub source: cmd_entry_flag,
    pub target: cmd_entry_flag,
    pub flags: ::core::ffi::c_int,
    pub exec: Option<unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmd_retval(pub ::core::ffi::c_int);
impl cmd_retval {
    pub const CMD_RETURN_ERROR: Self = Self(-1);
    pub const CMD_RETURN_NORMAL: Self = Self(0);
    pub const CMD_RETURN_WAIT: Self = Self(1);
    pub const CMD_RETURN_STOP: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_entry_flag {
    pub flag: ::core::ffi::c_char,
    pub r#type: cmd_find_type,
    pub flags: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct cmd_find_type(pub ::core::ffi::c_uint);
impl cmd_find_type {
    pub const CMD_FIND_PANE: Self = Self(0);
    pub const CMD_FIND_WINDOW: Self = Self(1);
    pub const CMD_FIND_SESSION: Self = Self(2);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_34(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_34 {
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
    pub entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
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
pub struct C2Rust_Unnamed_38(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_38 {
    pub const NQ: Self = Self(0);
    pub const SQ: Self = Self(1);
    pub const DQ: Self = Self(2);
}
pub use crate::src::platform::libc_bindings::NULL;
pub const CMD_LIST_PRINT_ESCAPED: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CMD_LIST_PRINT_NO_GROUPS: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_table: [*const cmd_entry; 93] = [
    &raw const cmd_attach_session_entry,
    &raw const cmd_bind_key_entry,
    &raw const cmd_break_pane_entry,
    &raw const cmd_capture_pane_entry,
    &raw const cmd_choose_buffer_entry,
    &raw const cmd_choose_client_entry,
    &raw const cmd_choose_tree_entry,
    &raw const cmd_clear_history_entry,
    &raw const cmd_clear_prompt_history_entry,
    &raw const cmd_clock_mode_entry,
    &raw const cmd_command_prompt_entry,
    &raw const cmd_confirm_before_entry,
    &raw const cmd_copy_mode_entry,
    &raw const cmd_customize_mode_entry,
    &raw const cmd_delete_buffer_entry,
    &raw const cmd_detach_client_entry,
    &raw const cmd_display_menu_entry,
    &raw const cmd_display_message_entry,
    &raw const cmd_display_popup_entry,
    &raw const cmd_display_panes_entry,
    &raw const cmd_find_window_entry,
    &raw const cmd_has_session_entry,
    &raw const cmd_if_shell_entry,
    &raw const cmd_join_pane_entry,
    &raw const cmd_kill_pane_entry,
    &raw const cmd_kill_server_entry,
    &raw const cmd_kill_session_entry,
    &raw const cmd_kill_window_entry,
    &raw const cmd_last_pane_entry,
    &raw const cmd_last_window_entry,
    &raw const cmd_link_window_entry,
    &raw const cmd_list_buffers_entry,
    &raw const cmd_list_clients_entry,
    &raw const cmd_list_commands_entry,
    &raw const cmd_list_keys_entry,
    &raw const cmd_list_panes_entry,
    &raw const cmd_list_sessions_entry,
    &raw const cmd_list_windows_entry,
    &raw const cmd_load_buffer_entry,
    &raw const cmd_lock_client_entry,
    &raw const cmd_lock_server_entry,
    &raw const cmd_lock_session_entry,
    &raw const cmd_move_pane_entry,
    &raw const cmd_move_window_entry,
    &raw const cmd_new_pane_entry,
    &raw const cmd_new_session_entry,
    &raw const cmd_new_window_entry,
    &raw const cmd_next_layout_entry,
    &raw const cmd_next_window_entry,
    &raw const cmd_paste_buffer_entry,
    &raw const cmd_pipe_pane_entry,
    &raw const cmd_previous_layout_entry,
    &raw const cmd_previous_window_entry,
    &raw const cmd_refresh_client_entry,
    &raw const cmd_rename_session_entry,
    &raw const cmd_rename_window_entry,
    &raw const cmd_resize_pane_entry,
    &raw const cmd_resize_window_entry,
    &raw const cmd_respawn_pane_entry,
    &raw const cmd_respawn_window_entry,
    &raw const cmd_rotate_window_entry,
    &raw const cmd_run_shell_entry,
    &raw const cmd_save_buffer_entry,
    &raw const cmd_select_layout_entry,
    &raw const cmd_select_pane_entry,
    &raw const cmd_select_window_entry,
    &raw const cmd_send_keys_entry,
    &raw const cmd_send_prefix_entry,
    &raw const cmd_server_access_entry,
    &raw const cmd_set_buffer_entry,
    &raw const cmd_set_environment_entry,
    &raw const cmd_set_hook_entry,
    &raw const cmd_set_option_entry,
    &raw const cmd_set_window_option_entry,
    &raw const cmd_show_buffer_entry,
    &raw const cmd_show_environment_entry,
    &raw const cmd_show_hooks_entry,
    &raw const cmd_show_messages_entry,
    &raw const cmd_show_options_entry,
    &raw const cmd_show_prompt_history_entry,
    &raw const cmd_show_window_options_entry,
    &raw const cmd_source_file_entry,
    &raw const cmd_split_window_entry,
    &raw const cmd_start_server_entry,
    &raw const cmd_suspend_client_entry,
    &raw const cmd_swap_pane_entry,
    &raw const cmd_swap_window_entry,
    &raw const cmd_switch_client_entry,
    &raw const cmd_switch_mode_entry,
    &raw const cmd_unbind_key_entry,
    &raw const cmd_unlink_window_entry,
    &raw const cmd_wait_for_entry,
    ::core::ptr::null::<cmd_entry>(),
];
static mut cmd_list_next_group: u_int = 1 as u_int;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_log_argv(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut prefix: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut ap: ::core::ffi::VaList;
    let mut i: ::core::ffi::c_int = 0;
    ap = c2rust_args.clone();
    xvasprintf(&raw mut prefix, fmt, ap.clone());
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        log_debug(
            b"%s: argv[%d]=%s\0".as_ptr() as *const ::core::ffi::c_char,
            prefix,
            i,
            *argv.offset(i as isize),
        );
        i += 1;
    }
    free(prefix as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_prepend_argv(
    mut argc: *mut ::core::ffi::c_int,
    mut argv: *mut *mut *mut ::core::ffi::c_char,
    mut arg: *const ::core::ffi::c_char,
) {
    let mut new_argv: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut i: ::core::ffi::c_int = 0;
    new_argv = xreallocarray(
        NULL,
        (*argc + 1 as ::core::ffi::c_int) as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    *new_argv.offset(0isize) = xstrdup(arg);
    i = 0 as ::core::ffi::c_int;
    while i < *argc {
        *new_argv.offset((1 as ::core::ffi::c_int + i) as isize) = *(*argv)
            .offset(i as isize);
        i += 1;
    }
    free(*argv as *mut ::core::ffi::c_void);
    *argv = new_argv;
    *argc += 1;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_append_argv(
    mut argc: *mut ::core::ffi::c_int,
    mut argv: *mut *mut *mut ::core::ffi::c_char,
    mut arg: *const ::core::ffi::c_char,
) {
    *argv = xreallocarray(
        *argv as *mut ::core::ffi::c_void,
        (*argc + 1 as ::core::ffi::c_int) as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    let c2rust_fresh0 = *argc;
    *argc += 1;
    *(*argv).offset(c2rust_fresh0 as isize) = xstrdup(arg);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_pack_argv(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
    mut buf: *mut ::core::ffi::c_char,
    mut len: size_t,
) -> ::core::ffi::c_int {
    let mut arglen: size_t = 0;
    let mut i: ::core::ffi::c_int = 0;
    if argc == 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    cmd_log_argv(
        argc,
        argv,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_pack_argv\0".as_ptr() as *const ::core::ffi::c_char,
    );
    *buf = '\0' as ::core::ffi::c_char;
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        if strlcpy(buf, *argv.offset(i as isize), len) >= len {
            return -1 as ::core::ffi::c_int;
        }
        arglen = strlen(*argv.offset(i as isize)).wrapping_add(1 as size_t);
        buf = buf.offset(arglen as isize);
        len = len.wrapping_sub(arglen);
        i += 1;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_unpack_argv(
    mut buf: *mut ::core::ffi::c_char,
    mut len: size_t,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut i: ::core::ffi::c_int = 0;
    let mut arglen: size_t = 0;
    if argc == 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if argc < 0 as ::core::ffi::c_int || argc > 1000 as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    *argv = xcalloc(argc as size_t, ::core::mem::size_of::<*mut ::core::ffi::c_char>())
        as *mut *mut ::core::ffi::c_char;
    *buf.offset(len.wrapping_sub(1 as size_t) as isize) = '\0' as ::core::ffi::c_char;
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        if len == 0 as size_t {
            cmd_free_argv(argc, *argv);
            return -1 as ::core::ffi::c_int;
        }
        arglen = strlen(buf).wrapping_add(1 as size_t);
        *(*argv).offset(i as isize) = xstrdup(buf);
        buf = buf.offset(arglen as isize);
        len = len.wrapping_sub(arglen);
        i += 1;
    }
    cmd_log_argv(
        argc,
        *argv,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_unpack_argv\0".as_ptr() as *const ::core::ffi::c_char,
    );
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_copy_argv(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> *mut *mut ::core::ffi::c_char {
    let mut new_argv: *mut *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        *mut ::core::ffi::c_char,
    >();
    let mut i: ::core::ffi::c_int = 0;
    if argc == 0 as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    }
    new_argv = xcalloc(
        (argc + 1 as ::core::ffi::c_int) as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        if !(*argv.offset(i as isize)).is_null() {
            *new_argv.offset(i as isize) = xstrdup(*argv.offset(i as isize));
        }
        i += 1;
    }
    return new_argv;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_free_argv(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) {
    let mut i: ::core::ffi::c_int = 0;
    if argc == 0 as ::core::ffi::c_int {
        return;
    }
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        free(*argv.offset(i as isize) as *mut ::core::ffi::c_void);
        i += 1;
    }
    free(argv as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_stringify_argv(
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut len: size_t = 0 as size_t;
    let mut i: ::core::ffi::c_int = 0;
    if argc == 0 as ::core::ffi::c_int {
        return xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    }
    i = 0 as ::core::ffi::c_int;
    while i < argc {
        s = args_escape(*argv.offset(i as isize));
        log_debug(
            b"%s: %u %s = %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"cmd_stringify_argv\0".as_ptr() as *const ::core::ffi::c_char,
            i,
            *argv.offset(i as isize),
            s,
        );
        len = len.wrapping_add(strlen(s).wrapping_add(1 as size_t));
        buf = xrealloc(buf as *mut ::core::ffi::c_void, len) as *mut ::core::ffi::c_char;
        if i == 0 as ::core::ffi::c_int {
            *buf = '\0' as ::core::ffi::c_char;
        } else {
            strlcat(buf, b" \0".as_ptr() as *const ::core::ffi::c_char, len);
        }
        strlcat(buf, s, len);
        free(s as *mut ::core::ffi::c_void);
        i += 1;
    }
    return buf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_entry(mut cmd: *mut cmd) -> *const cmd_entry {
    return (*cmd).entry;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_args(mut cmd: *mut cmd) -> *mut args {
    return (*cmd).args;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_group(mut cmd: *mut cmd) -> u_int {
    return (*cmd).group;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_source(
    mut cmd: *mut cmd,
    mut file: *mut *const ::core::ffi::c_char,
    mut line: *mut u_int,
) {
    if !file.is_null() {
        *file = (*cmd).file;
    }
    if !line.is_null() {
        *line = (*cmd).line;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_parse_flags(mut cmd: *mut cmd) -> ::core::ffi::c_int {
    return (*cmd).parse_flags;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_get_alias(
    mut name: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut ov: *mut options_value = ::core::ptr::null_mut::<options_value>();
    let mut wanted: size_t = 0;
    let mut n: size_t = 0;
    let mut equals: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    o = options_get_only(
        global_options,
        b"command-alias\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if o.is_null() {
        return ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    wanted = strlen(name);
    a = options_array_first(o);
    while !a.is_null() {
        ov = options_array_item_value(a);
        equals = strchr((*ov).string, '=' as ::core::ffi::c_int);
        if !equals.is_null() {
            n = equals.offset_from((*ov).string) as size_t;
            if n == wanted && strncmp(name, (*ov).string, n) == 0 as ::core::ffi::c_int {
                return xstrdup(equals.offset(1 as ::core::ffi::c_int as isize));
            }
        }
        a = options_array_next(a);
    }
    return ::core::ptr::null_mut::<::core::ffi::c_char>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_find(
    mut name: *const ::core::ffi::c_char,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *const cmd_entry {
    let mut r#loop: *mut *const cmd_entry = ::core::ptr::null_mut::<*const cmd_entry>();
    let mut entry: *const cmd_entry = ::core::ptr::null::<cmd_entry>();
    let mut found: *const cmd_entry = ::core::ptr::null::<cmd_entry>();
    let mut ambiguous: ::core::ffi::c_int = 0;
    let mut s: [::core::ffi::c_char; 8192] = [0; 8192];
    ambiguous = 0 as ::core::ffi::c_int;
    r#loop = &raw mut cmd_table as *mut *const cmd_entry;
    while !(*r#loop).is_null() {
        entry = *r#loop;
        if !(*entry).alias.is_null()
            && strcmp((*entry).alias, name) == 0 as ::core::ffi::c_int
        {
            ambiguous = 0 as ::core::ffi::c_int;
            found = entry;
            break;
        } else {
            if strncmp((*entry).name, name, strlen(name)) == 0 as ::core::ffi::c_int {
                if !found.is_null() {
                    ambiguous = 1 as ::core::ffi::c_int;
                }
                found = entry;
                if strcmp((*entry).name, name) == 0 as ::core::ffi::c_int {
                    break;
                }
            }
            r#loop = r#loop.offset(1);
        }
    }
    if ambiguous != 0 {
        *(&raw mut s as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
        r#loop = &raw mut cmd_table as *mut *const cmd_entry;
        while !(*r#loop).is_null() {
            entry = *r#loop;
            if strncmp((*entry).name, name, strlen(name)) == 0 as ::core::ffi::c_int {
                if strlcat(
                    &raw mut s as *mut ::core::ffi::c_char,
                    (*entry).name,
                    ::core::mem::size_of::<[::core::ffi::c_char; 8192]>(),
                ) >= ::core::mem::size_of::<[::core::ffi::c_char; 8192]>()
                {
                    break;
                }
                if strlcat(
                    &raw mut s as *mut ::core::ffi::c_char,
                    b", \0".as_ptr() as *const ::core::ffi::c_char,
                    ::core::mem::size_of::<[::core::ffi::c_char; 8192]>(),
                ) >= ::core::mem::size_of::<[::core::ffi::c_char; 8192]>()
                {
                    break;
                }
            }
            r#loop = r#loop.offset(1);
        }
        s[strlen(&raw mut s as *mut ::core::ffi::c_char).wrapping_sub(2 as size_t)] = '\0'
            as ::core::ffi::c_char;
        xasprintf(
            cause,
            b"ambiguous command: %s, could be: %s\0".as_ptr()
                as *const ::core::ffi::c_char,
            name,
            &raw mut s as *mut ::core::ffi::c_char,
        );
        return ::core::ptr::null::<cmd_entry>();
    } else {
        if found.is_null() {
            xasprintf(
                cause,
                b"unknown command: %s\0".as_ptr() as *const ::core::ffi::c_char,
                name,
            );
            return ::core::ptr::null::<cmd_entry>();
        }
        return found;
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_parse(
    mut values: *mut args_value,
    mut count: u_int,
    mut file: *const ::core::ffi::c_char,
    mut line: u_int,
    mut parse_flags: ::core::ffi::c_int,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut cmd {
    let mut entry: *const cmd_entry = ::core::ptr::null::<cmd_entry>();
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut args: *mut args = ::core::ptr::null_mut::<args>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if count == 0 as u_int
        || (*values.offset(0isize)).r#type.0 != args_type::ARGS_STRING.0
    {
        xasprintf(cause, b"no command\0".as_ptr() as *const ::core::ffi::c_char);
        return ::core::ptr::null_mut::<cmd>();
    }
    entry = cmd_find((*values.offset(0isize)).c2rust_unnamed.string, cause);
    if entry.is_null() {
        return ::core::ptr::null_mut::<cmd>();
    }
    args = args_parse(&raw const (*entry).args, values, count, &raw mut error);
    if args.is_null() && error.is_null() {
        xasprintf(
            cause,
            b"usage: %s %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*entry).name,
            (*entry).usage,
        );
        return ::core::ptr::null_mut::<cmd>();
    }
    if args.is_null() {
        xasprintf(
            cause,
            b"command %s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*entry).name,
            error,
        );
        free(error as *mut ::core::ffi::c_void);
        return ::core::ptr::null_mut::<cmd>();
    }
    cmd = xcalloc(1 as size_t, ::core::mem::size_of::<cmd>()) as *mut cmd;
    (*cmd).entry = entry;
    (*cmd).args = args;
    (*cmd).parse_flags = parse_flags;
    if !file.is_null() {
        (*cmd).file = xstrdup(file);
    }
    (*cmd).line = line;
    return cmd;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_free(mut cmd: *mut cmd) {
    free((*cmd).file as *mut ::core::ffi::c_void);
    args_free((*cmd).args);
    free(cmd as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_copy(
    mut cmd: *mut cmd,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> *mut cmd {
    let mut new_cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    new_cmd = xcalloc(1 as size_t, ::core::mem::size_of::<cmd>()) as *mut cmd;
    (*new_cmd).entry = (*cmd).entry;
    (*new_cmd).args = args_copy((*cmd).args, argc, argv);
    if !(*cmd).file.is_null() {
        (*new_cmd).file = xstrdup((*cmd).file);
    }
    (*new_cmd).line = (*cmd).line;
    return new_cmd;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_print(mut cmd: *mut cmd) -> *mut ::core::ffi::c_char {
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    s = args_print((*cmd).args);
    if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        xasprintf(
            &raw mut out,
            b"%s %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*cmd).entry).name,
            s,
        );
    } else {
        out = xstrdup((*(*cmd).entry).name);
    }
    free(s as *mut ::core::ffi::c_void);
    return out;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_new() -> *mut cmd_list {
    let mut cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    cmdlist = xcalloc(1 as size_t, ::core::mem::size_of::<cmd_list>()) as *mut cmd_list;
    (*cmdlist).references = 1 as ::core::ffi::c_int;
    let c2rust_fresh1 = cmd_list_next_group;
    cmd_list_next_group = cmd_list_next_group.wrapping_add(1);
    (*cmdlist).group = c2rust_fresh1;
    (*cmdlist).list = xcalloc(1 as size_t, ::core::mem::size_of::<cmds>()) as *mut cmds;
    (*(*cmdlist).list).tqh_first = ::core::ptr::null_mut::<cmd>();
    (*(*cmdlist).list).tqh_last = &raw mut (*(*cmdlist).list).tqh_first;
    return cmdlist;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_append(mut cmdlist: *mut cmd_list, mut cmd: *mut cmd) {
    (*cmd).group = (*cmdlist).group;
    (*cmd).qentry.tqe_next = ::core::ptr::null_mut::<cmd>();
    (*cmd).qentry.tqe_prev = (*(*cmdlist).list).tqh_last;
    *(*(*cmdlist).list).tqh_last = cmd;
    (*(*cmdlist).list).tqh_last = &raw mut (*cmd).qentry.tqe_next;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_append_all(
    mut cmdlist: *mut cmd_list,
    mut from: *mut cmd_list,
) {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    cmd = (*(*from).list).tqh_first;
    while !cmd.is_null() {
        (*cmd).group = (*cmdlist).group;
        cmd = (*cmd).qentry.tqe_next;
    }
    if !(*(*from).list).tqh_first.is_null() {
        *(*(*cmdlist).list).tqh_last = (*(*from).list).tqh_first;
        (*(*(*from).list).tqh_first).qentry.tqe_prev = (*(*cmdlist).list).tqh_last;
        (*(*cmdlist).list).tqh_last = (*(*from).list).tqh_last;
        (*(*from).list).tqh_first = ::core::ptr::null_mut::<cmd>();
        (*(*from).list).tqh_last = &raw mut (*(*from).list).tqh_first;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_move(
    mut cmdlist: *mut cmd_list,
    mut from: *mut cmd_list,
) {
    if !(*(*from).list).tqh_first.is_null() {
        *(*(*cmdlist).list).tqh_last = (*(*from).list).tqh_first;
        (*(*(*from).list).tqh_first).qentry.tqe_prev = (*(*cmdlist).list).tqh_last;
        (*(*cmdlist).list).tqh_last = (*(*from).list).tqh_last;
        (*(*from).list).tqh_first = ::core::ptr::null_mut::<cmd>();
        (*(*from).list).tqh_last = &raw mut (*(*from).list).tqh_first;
    }
    let c2rust_fresh3 = cmd_list_next_group;
    cmd_list_next_group = cmd_list_next_group.wrapping_add(1);
    (*cmdlist).group = c2rust_fresh3;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_free(mut cmdlist: *mut cmd_list) {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut cmd1: *mut cmd = ::core::ptr::null_mut::<cmd>();
    (*cmdlist).references -= 1;
    if (*cmdlist).references != 0 as ::core::ffi::c_int {
        return;
    }
    cmd = (*(*cmdlist).list).tqh_first;
    while !cmd.is_null()
        && {
            cmd1 = (*cmd).qentry.tqe_next;
            1 as ::core::ffi::c_int != 0
        }
    {
        if !(*cmd).qentry.tqe_next.is_null() {
            (*(*cmd).qentry.tqe_next).qentry.tqe_prev = (*cmd).qentry.tqe_prev;
        } else {
            (*(*cmdlist).list).tqh_last = (*cmd).qentry.tqe_prev;
        }
        *(*cmd).qentry.tqe_prev = (*cmd).qentry.tqe_next;
        cmd_free(cmd);
        cmd = cmd1;
    }
    free((*cmdlist).list as *mut ::core::ffi::c_void);
    free(cmdlist as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_copy(
    mut cmdlist: *const cmd_list,
    mut argc: ::core::ffi::c_int,
    mut argv: *mut *mut ::core::ffi::c_char,
) -> *mut cmd_list {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut new_cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut new_cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut group: u_int = (*cmdlist).group;
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    s = cmd_list_print(cmdlist, 0 as ::core::ffi::c_int);
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_list_copy\0".as_ptr() as *const ::core::ffi::c_char,
        s,
    );
    free(s as *mut ::core::ffi::c_void);
    new_cmdlist = cmd_list_new();
    cmd = (*(*cmdlist).list).tqh_first;
    while !cmd.is_null() {
        if (*cmd).group != group {
            let c2rust_fresh2 = cmd_list_next_group;
            cmd_list_next_group = cmd_list_next_group.wrapping_add(1);
            (*new_cmdlist).group = c2rust_fresh2;
            group = (*cmd).group;
        }
        new_cmd = cmd_copy(cmd, argc, argv) as *mut cmd;
        cmd_list_append(new_cmdlist, new_cmd);
        cmd = (*cmd).qentry.tqe_next;
    }
    s = cmd_list_print(new_cmdlist, 0 as ::core::ffi::c_int);
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_list_copy\0".as_ptr() as *const ::core::ffi::c_char,
        s,
    );
    free(s as *mut ::core::ffi::c_void);
    return new_cmdlist;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_print(
    mut cmdlist: *const cmd_list,
    mut flags: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut next: *mut cmd = ::core::ptr::null_mut::<cmd>();
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut this: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut len: size_t = 0;
    let mut separator: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut escaped: ::core::ffi::c_int = flags & CMD_LIST_PRINT_ESCAPED;
    let mut no_groups: ::core::ffi::c_int = flags & CMD_LIST_PRINT_NO_GROUPS;
    let mut single_separator: *const ::core::ffi::c_char = if escaped != 0 {
        b" \\; \0".as_ptr() as *const ::core::ffi::c_char
    } else {
        b" ; \0".as_ptr() as *const ::core::ffi::c_char
    };
    let mut double_separator: *const ::core::ffi::c_char = if escaped != 0 {
        b" \\;\\; \0".as_ptr() as *const ::core::ffi::c_char
    } else {
        b" ;; \0".as_ptr() as *const ::core::ffi::c_char
    };
    len = 1 as size_t;
    buf = xcalloc(1 as size_t, len) as *mut ::core::ffi::c_char;
    cmd = (*(*cmdlist).list).tqh_first;
    while !cmd.is_null() {
        this = cmd_print(cmd);
        len = len.wrapping_add(strlen(this).wrapping_add(6 as size_t));
        buf = xrealloc(buf as *mut ::core::ffi::c_void, len) as *mut ::core::ffi::c_char;
        strlcat(buf, this, len);
        next = (*cmd).qentry.tqe_next;
        if !next.is_null() {
            if no_groups == 0 && (*cmd).group != (*next).group {
                separator = double_separator;
            } else {
                separator = single_separator;
            }
            strlcat(buf, separator, len);
        }
        free(this as *mut ::core::ffi::c_void);
        cmd = (*cmd).qentry.tqe_next;
    }
    return buf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_first(mut cmdlist: *mut cmd_list) -> *mut cmd {
    return (*(*cmdlist).list).tqh_first;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_next(mut cmd: *mut cmd) -> *mut cmd {
    return (*cmd).qentry.tqe_next;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_all_have(
    mut cmdlist: *mut cmd_list,
    mut flag: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    cmd = (*(*cmdlist).list).tqh_first;
    while !cmd.is_null() {
        if !(*(*cmd).entry).flags & flag != 0 {
            return 0 as ::core::ffi::c_int;
        }
        cmd = (*cmd).qentry.tqe_next;
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_list_any_have(
    mut cmdlist: *mut cmd_list,
    mut flag: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut cmd: *mut cmd = ::core::ptr::null_mut::<cmd>();
    cmd = (*(*cmdlist).list).tqh_first;
    while !cmd.is_null() {
        if (*(*cmd).entry).flags & flag != 0 {
            return 1 as ::core::ffi::c_int;
        }
        cmd = (*cmd).qentry.tqe_next;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_mouse_at(
    mut wp: *mut window_pane,
    mut m: *mut mouse_event,
    mut xp: *mut u_int,
    mut yp: *mut u_int,
    mut last: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    if last != 0 {
        x = (*m).lx.wrapping_add((*m).ox);
        y = (*m).ly.wrapping_add((*m).oy);
    } else {
        x = (*m).x.wrapping_add((*m).ox);
        y = (*m).y.wrapping_add((*m).oy);
    }
    log_debug(
        b"%s: x=%u, y=%u%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_mouse_at\0".as_ptr() as *const ::core::ffi::c_char,
        x,
        y,
        if last != 0 {
            b" (last)\0".as_ptr() as *const ::core::ffi::c_char
        } else {
            b"\0".as_ptr() as *const ::core::ffi::c_char
        },
    );
    if (*m).statusat == 0 as ::core::ffi::c_int && y >= (*m).statuslines {
        y = y.wrapping_sub((*m).statuslines);
    }
    if (x as ::core::ffi::c_int) < (*wp).xoff
        || x as ::core::ffi::c_int >= (*wp).xoff + (*wp).sx as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    if (y as ::core::ffi::c_int) < (*wp).yoff
        || y as ::core::ffi::c_int >= (*wp).yoff + (*wp).sy as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    if !xp.is_null() {
        *xp = x.wrapping_sub((*wp).xoff as u_int);
    }
    if !yp.is_null() {
        *yp = y.wrapping_sub((*wp).yoff as u_int);
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_mouse_window(
    mut m: *mut mouse_event,
    mut sp: *mut *mut session,
) -> *mut winlink {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if (*m).valid == 0 {
        return ::core::ptr::null_mut::<winlink>();
    }
    if (*m).s == -1 as ::core::ffi::c_int
        || {
            s = session_find_by_id((*m).s as u_int);
            s.is_null()
        }
    {
        return ::core::ptr::null_mut::<winlink>();
    }
    if (*m).w == -1 as ::core::ffi::c_int {
        wl = (*s).curw;
    } else {
        w = window_find_by_id((*m).w as u_int);
        if w.is_null() {
            return ::core::ptr::null_mut::<winlink>();
        }
        wl = winlink_find_by_window(&raw mut (*s).windows, w);
    }
    if !sp.is_null() {
        *sp = s;
    }
    return wl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_mouse_pane(
    mut m: *mut mouse_event,
    mut sp: *mut *mut session,
    mut wlp: *mut *mut winlink,
) -> *mut window_pane {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    wl = cmd_mouse_window(m, sp);
    if wl.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    if (*m).wp == -1 as ::core::ffi::c_int {
        wp = (*(*wl).window).active;
    } else {
        wp = window_pane_find_by_id((*m).wp as u_int);
        if wp.is_null() {
            return ::core::ptr::null_mut::<window_pane>();
        }
        if window_has_pane((*wl).window, wp) == 0 {
            return ::core::ptr::null_mut::<window_pane>();
        }
    }
    if !(*(*wl).window).modal.is_null() && wp != (*(*wl).window).modal {
        return ::core::ptr::null_mut::<window_pane>();
    }
    if !wlp.is_null() {
        *wlp = wl;
    }
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cmd_template_replace(
    mut template: *const ::core::ffi::c_char,
    mut s: *const ::core::ffi::c_char,
    mut idx: ::core::ffi::c_int,
) -> *mut ::core::ffi::c_char {
    let mut ch: ::core::ffi::c_char = 0;
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut ptr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let dquote: [::core::ffi::c_char; 6] = ::core::mem::transmute::<
        [u8; 6],
        [::core::ffi::c_char; 6],
    >(*b"\"\\$;~\0");
    let mut replaced: ::core::ffi::c_int = 0;
    let mut len: size_t = 0;
    let mut slen: size_t = 0;
    let mut quote: C2Rust_Unnamed_38 = C2Rust_Unnamed_38::NQ;
    if (strchr(template, '%' as ::core::ffi::c_int) as *const ::core::ffi::c_char)
        .is_null()
    {
        return xstrdup(template);
    }
    buf = xmalloc(1 as size_t) as *mut ::core::ffi::c_char;
    *buf = '\0' as ::core::ffi::c_char;
    len = 0 as size_t;
    replaced = 0 as ::core::ffi::c_int;
    ptr = template;
    's_186: while *ptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        's_167: {
            let c2rust_fresh4 = ptr;
            ptr = ptr.offset(1);
            ch = *c2rust_fresh4;
            match ch as ::core::ffi::c_int {
                37 => {
                    if *ptr as ::core::ffi::c_int >= '1' as ::core::ffi::c_int
                        && *ptr as ::core::ffi::c_int <= '9' as ::core::ffi::c_int
                        && *ptr as ::core::ffi::c_int - '0' as ::core::ffi::c_int == idx
                    {
                        ptr = ptr.offset(1);
                        quote = C2Rust_Unnamed_38::NQ;
                        if *ptr as ::core::ffi::c_int == '%' as ::core::ffi::c_int {
                            quote = C2Rust_Unnamed_38::DQ;
                            ptr = ptr.offset(1);
                        }
                    } else if *ptr as ::core::ffi::c_int != '%' as ::core::ffi::c_int
                        || replaced != 0
                    {
                        break 's_167;
                    } else {
                        replaced = 1 as ::core::ffi::c_int;
                        ptr = ptr.offset(1);
                        quote = C2Rust_Unnamed_38::SQ;
                        if *ptr as ::core::ffi::c_int == '%' as ::core::ffi::c_int {
                            quote = C2Rust_Unnamed_38::DQ;
                            ptr = ptr.offset(1);
                        }
                    }
                    slen = strlen(s);
                    if slen >= (SIZE_MAX as size_t).wrapping_div(4 as size_t)
                        || len
                            > (SIZE_MAX as size_t)
                                .wrapping_sub(slen.wrapping_mul(4 as size_t))
                                .wrapping_sub(1 as size_t)
                    {
                        fatalx(
                            b"argument too long\0".as_ptr() as *const ::core::ffi::c_char,
                        );
                    }
                    buf = xrealloc(
                        buf as *mut ::core::ffi::c_void,
                        len
                            .wrapping_add(slen.wrapping_mul(4 as size_t))
                            .wrapping_add(1 as size_t),
                    ) as *mut ::core::ffi::c_char;
                    cp = s;
                    while *cp as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
                        if quote.0 == C2Rust_Unnamed_38::SQ.0
                            && *cp as ::core::ffi::c_int == '\'' as ::core::ffi::c_int
                        {
                            let c2rust_fresh5 = len;
                            len = len.wrapping_add(1);
                            *buf.offset(c2rust_fresh5 as isize) = '\''
                                as ::core::ffi::c_char;
                            let c2rust_fresh6 = len;
                            len = len.wrapping_add(1);
                            *buf.offset(c2rust_fresh6 as isize) = '\\'
                                as ::core::ffi::c_char;
                            let c2rust_fresh7 = len;
                            len = len.wrapping_add(1);
                            *buf.offset(c2rust_fresh7 as isize) = '\''
                                as ::core::ffi::c_char;
                            let c2rust_fresh8 = len;
                            len = len.wrapping_add(1);
                            *buf.offset(c2rust_fresh8 as isize) = '\''
                                as ::core::ffi::c_char;
                        } else {
                            if quote.0 == C2Rust_Unnamed_38::DQ.0
                                && !(strchr(
                                    &raw const dquote as *const ::core::ffi::c_char,
                                    *cp as ::core::ffi::c_int,
                                ) as *const ::core::ffi::c_char)
                                    .is_null()
                            {
                                let c2rust_fresh9 = len;
                                len = len.wrapping_add(1);
                                *buf.offset(c2rust_fresh9 as isize) = '\\'
                                    as ::core::ffi::c_char;
                            }
                            let c2rust_fresh10 = len;
                            len = len.wrapping_add(1);
                            *buf.offset(c2rust_fresh10 as isize) = *cp;
                        }
                        cp = cp.offset(1);
                    }
                    *buf.offset(len as isize) = '\0' as ::core::ffi::c_char;
                    continue 's_186;
                }
                _ => {}
            }
        }
        if len > (SIZE_MAX as size_t).wrapping_sub(2 as size_t) {
            fatalx(b"argument too long\0".as_ptr() as *const ::core::ffi::c_char);
        }
        buf = xrealloc(buf as *mut ::core::ffi::c_void, len.wrapping_add(2 as size_t))
            as *mut ::core::ffi::c_char;
        let c2rust_fresh11 = len;
        len = len.wrapping_add(1);
        *buf.offset(c2rust_fresh11 as isize) = ch;
        *buf.offset(len as isize) = '\0' as ::core::ffi::c_char;
    }
    log_debug(
        b"%s: %s -> %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"cmd_template_replace\0".as_ptr() as *const ::core::ffi::c_char,
        template,
        buf,
    );
    return buf;
}
