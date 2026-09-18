pub use crate::src::command::arguments::args;
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::tty::tty;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::config::options::options;
pub use crate::src::command::cmd::{cmd, cmd_retval};
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, window, window_pane};
pub use crate::src::mux::window::colour_palette;
pub use crate::src::mux::window::layout_cell;
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;


pub use crate::src::command::cmd::cmd_entry;
pub use crate::src::command::cmd::{cmd_entry_flag, cmd_find_type};
pub use crate::src::command::arguments::args_parse;

unsafe extern "C" {
    unsafe fn events_fire_window(_: *const ::core::ffi::c_char, _: *mut window);
    unsafe fn options_set_parent(_: *mut options, _: *mut options);
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn cmd_get_args(_: *mut cmd) -> *mut args;
    unsafe fn cmdq_get_target(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_get_source(_: *mut cmdq_item) -> *mut cmd_find_state;
    unsafe fn cmdq_error(_: *mut cmdq_item, _: *const ::core::ffi::c_char, ...);
    unsafe fn server_client_remove_pane(_: *mut window_pane);
    unsafe fn server_redraw_window(_: *mut window);
    unsafe fn colour_palette_from_option(_: *mut colour_palette, _: *mut options);
    unsafe fn redraw_invalidate_scene(_: *mut window);
    unsafe fn window_set_active_pane(
        _: *mut window,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn window_fire_pane_moved(
        _: *mut window_pane,
        _: *mut window,
        _: ::core::ffi::c_int,
        _: *mut window,
        _: ::core::ffi::c_int,
    );
    unsafe fn window_push_zoom(
        _: *mut window,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn window_pop_zoom(_: *mut window) -> ::core::ffi::c_int;
    unsafe fn window_pane_resize(_: *mut window_pane, _: u_int, _: u_int);
    unsafe fn window_pane_stack_remove(
        _: *mut crate::src::mux::window::window_panes,
        _: *mut window_pane,
    );
    unsafe fn window_pane_is_floating(_: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn layout_cell_is_tiled(_: *mut layout_cell) -> ::core::ffi::c_int;
    unsafe fn layout_fix_panes(_: *mut window, _: *mut window_pane);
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
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CMD_FIND_DEFAULT_MARKED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut cmd_swap_pane_entry: cmd_entry = cmd_entry {
    name: b"swap-pane\0".as_ptr() as *const ::core::ffi::c_char,
    alias: b"swapp\0".as_ptr() as *const ::core::ffi::c_char,
    args: args_parse {
        template: b"dDs:t:UZ\0".as_ptr() as *const ::core::ffi::c_char,
        lower: 0 as ::core::ffi::c_int,
        upper: 0 as ::core::ffi::c_int,
        cb: None,
    },
    usage: b"[-dDUZ] [-s src-pane] [-t dst-pane]\0".as_ptr()
        as *const ::core::ffi::c_char,
    source: cmd_entry_flag {
        flag: 's' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: CMD_FIND_DEFAULT_MARKED,
    },
    target: cmd_entry_flag {
        flag: 't' as ::core::ffi::c_char,
        r#type: cmd_find_type::CMD_FIND_PANE,
        flags: 0 as ::core::ffi::c_int,
    },
    flags: 0 as ::core::ffi::c_int,
    exec: Some(
        cmd_swap_pane_exec
            as unsafe extern "C" fn(*mut cmd, *mut cmdq_item) -> cmd_retval,
    ),
};
unsafe extern "C" fn cmd_swap_pane_next_tiled_pane(
    mut wp: *mut window_pane,
) -> *mut window_pane {
    while !wp.is_null() && layout_cell_is_tiled((*wp).layout_cell) == 0 {
        wp = (*wp).entry.tqe_next;
    }
    return wp;
}
unsafe extern "C" fn cmd_swap_pane_prev_tiled_pane(
    mut wp: *mut window_pane,
) -> *mut window_pane {
    while !wp.is_null() && layout_cell_is_tiled((*wp).layout_cell) == 0 {
        wp = *(*((*wp).entry.tqe_prev as *mut window_panes)).tqh_last;
    }
    return wp;
}
unsafe extern "C" fn cmd_swap_pane_exec(
    mut self_0: *mut cmd,
    mut item: *mut cmdq_item,
) -> cmd_retval {
    let mut args: *mut args = cmd_get_args(self_0);
    let mut source: *mut cmd_find_state = cmdq_get_source(item);
    let mut target: *mut cmd_find_state = cmdq_get_target(item);
    let mut src_w: *mut window = ::core::ptr::null_mut::<window>();
    let mut dst_w: *mut window = ::core::ptr::null_mut::<window>();
    let mut tmp_wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut src_wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut dst_wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut src_lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut dst_lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut xoff: u_int = 0;
    let mut yoff: u_int = 0;
    let mut src_idx: ::core::ffi::c_int = 0;
    let mut dst_idx: ::core::ffi::c_int = 0;
    dst_w = (*(*target).wl).window;
    dst_wp = (*target).wp;
    dst_idx = (*(*target).wl).idx;
    src_w = (*(*source).wl).window;
    src_wp = (*source).wp;
    src_idx = (*(*source).wl).idx;
    if src_wp == (*src_w).modal || dst_wp == (*dst_w).modal {
        cmdq_error(item, b"pane is modal\0".as_ptr() as *const ::core::ffi::c_char);
        return cmd_retval::CMD_RETURN_ERROR;
    }
    if window_push_zoom(dst_w, 0 as ::core::ffi::c_int, args_has(args, 'Z' as u_char))
        != 0
    {
        server_redraw_window(dst_w);
    }
    if args_has(args, 'D' as u_char) != 0 {
        if window_pane_is_floating(dst_wp) != 0 {
            cmdq_error(
                item,
                b"cannot swap down on floating pane\0".as_ptr()
                    as *const ::core::ffi::c_char,
            );
            return cmd_retval::CMD_RETURN_ERROR;
        }
        src_w = dst_w;
        src_wp = (*dst_wp).entry.tqe_next;
        src_wp = cmd_swap_pane_next_tiled_pane(src_wp);
        if src_wp.is_null() {
            src_wp = (*dst_w).panes.tqh_first;
            src_wp = cmd_swap_pane_next_tiled_pane(src_wp);
        }
    } else if args_has(args, 'U' as u_char) != 0 {
        if window_pane_is_floating(dst_wp) != 0 {
            cmdq_error(
                item,
                b"cannot swap up on floating pane\0".as_ptr()
                    as *const ::core::ffi::c_char,
            );
            return cmd_retval::CMD_RETURN_ERROR;
        }
        src_w = dst_w;
        src_wp = *(*((*dst_wp).entry.tqe_prev as *mut window_panes)).tqh_last;
        src_wp = cmd_swap_pane_prev_tiled_pane(src_wp);
        if src_wp.is_null() {
            src_wp = *(*((*dst_w).panes.tqh_last as *mut window_panes)).tqh_last;
            src_wp = cmd_swap_pane_prev_tiled_pane(src_wp);
        }
    }
    if src_w != dst_w
        && window_push_zoom(
            src_w,
            0 as ::core::ffi::c_int,
            args_has(args, 'Z' as u_char),
        ) != 0
    {
        server_redraw_window(src_w);
    }
    if src_wp != dst_wp {
        server_client_remove_pane(src_wp);
        server_client_remove_pane(dst_wp);
        tmp_wp = *(*((*dst_wp).entry.tqe_prev as *mut window_panes)).tqh_last;
        if !(*dst_wp).entry.tqe_next.is_null() {
            (*(*dst_wp).entry.tqe_next).entry.tqe_prev = (*dst_wp).entry.tqe_prev;
        } else {
            (*dst_w).panes.tqh_last = (*dst_wp).entry.tqe_prev;
        }
        *(*dst_wp).entry.tqe_prev = (*dst_wp).entry.tqe_next;
        (*dst_wp).entry.tqe_next = (*src_wp).entry.tqe_next;
        if !(*dst_wp).entry.tqe_next.is_null() {
            (*(*dst_wp).entry.tqe_next).entry.tqe_prev = &raw mut (*dst_wp)
                .entry
                .tqe_next;
        } else {
            (*src_w).panes.tqh_last = &raw mut (*dst_wp).entry.tqe_next;
        }
        (*dst_wp).entry.tqe_prev = (*src_wp).entry.tqe_prev;
        *(*dst_wp).entry.tqe_prev = dst_wp;
        if tmp_wp == src_wp {
            tmp_wp = dst_wp;
        }
        if tmp_wp.is_null() {
            (*src_wp).entry.tqe_next = (*dst_w).panes.tqh_first;
            if !(*src_wp).entry.tqe_next.is_null() {
                (*(*dst_w).panes.tqh_first).entry.tqe_prev = &raw mut (*src_wp)
                    .entry
                    .tqe_next;
            } else {
                (*dst_w).panes.tqh_last = &raw mut (*src_wp).entry.tqe_next;
            }
            (*dst_w).panes.tqh_first = src_wp;
            (*src_wp).entry.tqe_prev = &raw mut (*dst_w).panes.tqh_first;
        } else {
            (*src_wp).entry.tqe_next = (*tmp_wp).entry.tqe_next;
            if !(*src_wp).entry.tqe_next.is_null() {
                (*(*src_wp).entry.tqe_next).entry.tqe_prev = &raw mut (*src_wp)
                    .entry
                    .tqe_next;
            } else {
                (*dst_w).panes.tqh_last = &raw mut (*src_wp).entry.tqe_next;
            }
            (*tmp_wp).entry.tqe_next = src_wp;
            (*src_wp).entry.tqe_prev = &raw mut (*tmp_wp).entry.tqe_next;
        }
        tmp_wp = *(*((*dst_wp).zentry.tqe_prev as *mut window_panes)).tqh_last;
        if !(*dst_wp).zentry.tqe_next.is_null() {
            (*(*dst_wp).zentry.tqe_next).zentry.tqe_prev = (*dst_wp).zentry.tqe_prev;
        } else {
            (*dst_w).z_index.tqh_last = (*dst_wp).zentry.tqe_prev;
        }
        *(*dst_wp).zentry.tqe_prev = (*dst_wp).zentry.tqe_next;
        (*dst_wp).zentry.tqe_next = (*src_wp).zentry.tqe_next;
        if !(*dst_wp).zentry.tqe_next.is_null() {
            (*(*dst_wp).zentry.tqe_next).zentry.tqe_prev = &raw mut (*dst_wp)
                .zentry
                .tqe_next;
        } else {
            (*src_w).z_index.tqh_last = &raw mut (*dst_wp).zentry.tqe_next;
        }
        (*dst_wp).zentry.tqe_prev = (*src_wp).zentry.tqe_prev;
        *(*dst_wp).zentry.tqe_prev = dst_wp;
        if tmp_wp == src_wp {
            tmp_wp = dst_wp;
        }
        if tmp_wp.is_null() {
            (*src_wp).zentry.tqe_next = (*dst_w).z_index.tqh_first;
            if !(*src_wp).zentry.tqe_next.is_null() {
                (*(*dst_w).z_index.tqh_first).zentry.tqe_prev = &raw mut (*src_wp)
                    .zentry
                    .tqe_next;
            } else {
                (*dst_w).z_index.tqh_last = &raw mut (*src_wp).zentry.tqe_next;
            }
            (*dst_w).z_index.tqh_first = src_wp;
            (*src_wp).zentry.tqe_prev = &raw mut (*dst_w).z_index.tqh_first;
        } else {
            (*src_wp).zentry.tqe_next = (*tmp_wp).zentry.tqe_next;
            if !(*src_wp).zentry.tqe_next.is_null() {
                (*(*src_wp).zentry.tqe_next).zentry.tqe_prev = &raw mut (*src_wp)
                    .zentry
                    .tqe_next;
            } else {
                (*dst_w).z_index.tqh_last = &raw mut (*src_wp).zentry.tqe_next;
            }
            (*tmp_wp).zentry.tqe_next = src_wp;
            (*src_wp).zentry.tqe_prev = &raw mut (*tmp_wp).zentry.tqe_next;
        }
        src_lc = (*src_wp).layout_cell as *mut layout_cell;
        dst_lc = (*dst_wp).layout_cell as *mut layout_cell;
        (*src_lc).wp = dst_wp;
        (*dst_wp).layout_cell = src_lc as *mut layout_cell;
        (*dst_lc).wp = src_wp;
        (*src_wp).layout_cell = dst_lc as *mut layout_cell;
        (*src_wp).window = dst_w as *mut window;
        options_set_parent((*src_wp).options, (*dst_w).options);
        (*src_wp).flags |= PANE_STYLECHANGED | PANE_THEMECHANGED;
        (*dst_wp).window = src_w as *mut window;
        options_set_parent((*dst_wp).options, (*src_w).options);
        (*dst_wp).flags |= PANE_STYLECHANGED | PANE_THEMECHANGED;
        sx = (*src_wp).sx;
        sy = (*src_wp).sy;
        xoff = (*src_wp).xoff as u_int;
        yoff = (*src_wp).yoff as u_int;
        (*src_wp).xoff = (*dst_wp).xoff;
        (*src_wp).yoff = (*dst_wp).yoff;
        window_pane_resize(src_wp, (*dst_wp).sx, (*dst_wp).sy);
        (*dst_wp).xoff = xoff as ::core::ffi::c_int;
        (*dst_wp).yoff = yoff as ::core::ffi::c_int;
        window_pane_resize(dst_wp, sx, sy);
        if args_has(args, 'd' as u_char) == 0 {
            if src_w != dst_w {
                window_set_active_pane(src_w, dst_wp, 1 as ::core::ffi::c_int);
                window_set_active_pane(dst_w, src_wp, 1 as ::core::ffi::c_int);
            } else {
                tmp_wp = dst_wp;
                window_set_active_pane(src_w, tmp_wp, 1 as ::core::ffi::c_int);
            }
        } else {
            if (*src_w).active == src_wp {
                window_set_active_pane(src_w, dst_wp, 1 as ::core::ffi::c_int);
            }
            if (*dst_w).active == dst_wp {
                window_set_active_pane(dst_w, src_wp, 1 as ::core::ffi::c_int);
            }
        }
        if src_w != dst_w {
            window_pane_stack_remove(&raw mut (*src_w).last_panes, src_wp);
            window_pane_stack_remove(&raw mut (*dst_w).last_panes, dst_wp);
            colour_palette_from_option(&raw mut (*src_wp).palette, (*src_wp).options);
            colour_palette_from_option(&raw mut (*dst_wp).palette, (*dst_wp).options);
            layout_fix_panes(src_w, ::core::ptr::null_mut::<window_pane>());
            redraw_invalidate_scene(src_w);
            server_redraw_window(src_w);
        }
        layout_fix_panes(dst_w, ::core::ptr::null_mut::<window_pane>());
        redraw_invalidate_scene(dst_w);
        server_redraw_window(dst_w);
        if src_w != dst_w {
            window_fire_pane_moved(src_wp, src_w, src_idx, dst_w, dst_idx);
            window_fire_pane_moved(dst_wp, dst_w, dst_idx, src_w, src_idx);
        }
        events_fire_window(
            b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
            src_w,
        );
        if src_w != dst_w {
            events_fire_window(
                b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
                dst_w,
            );
        }
    }
    if window_pop_zoom(src_w) != 0 {
        server_redraw_window(src_w);
    }
    if src_w != dst_w && window_pop_zoom(dst_w) != 0 {
        server_redraw_window(dst_w);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
