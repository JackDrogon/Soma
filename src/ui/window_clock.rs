use crate::runtime::backend::soma_event_release as event_release;
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::screen_write::screen_write_ctx;
pub use crate::src::terminal::tty::tty;

pub use crate::src::command::arguments::args;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::config::options::options;
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, window, window_pane};
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::terminal::hyperlinks::hyperlinks;
pub use crate::src::mux::session::session;


pub use crate::src::terminal::screen_write::screen_write_citem;

unsafe extern "C" {
    #[link_name = "soma_event_add"]
    unsafe fn event_add(ev: *mut event, timeout: *const timeval) -> ::core::ffi::c_int;
    #[link_name = "soma_event_del"]
    unsafe fn event_del(_: *mut event) -> ::core::ffi::c_int;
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
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn format_free(_: *mut format_tree);
    unsafe fn format_create_defaults(
        _: *mut cmdq_item,
        _: *mut client,
        _: *mut session,
        _: *mut winlink,
        _: *mut window_pane,
    ) -> *mut format_tree;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    static grid_default_cell: grid_cell;
    unsafe fn screen_write_start(_: *mut screen_write_ctx, _: *mut screen);
    unsafe fn screen_write_stop(_: *mut screen_write_ctx);
    unsafe fn screen_write_puts(
        _: *mut screen_write_ctx,
        _: *const grid_cell,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn screen_write_putc(
        _: *mut screen_write_ctx,
        _: *const grid_cell,
        _: u_char,
    );
    unsafe fn screen_write_cursormove(
        _: *mut screen_write_ctx,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn screen_write_clearscreen(_: *mut screen_write_ctx, _: u_int);
    unsafe fn screen_init(_: *mut screen, _: u_int, _: u_int, _: u_int);
    unsafe fn screen_free(_: *mut screen);
    unsafe fn screen_resize(_: *mut screen, _: u_int, _: u_int, _: ::core::ffi::c_int);
    unsafe fn window_pane_reset_mode(_: *mut window_pane);
    unsafe fn style_apply(
        _: *mut grid_cell,
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: *mut format_tree,
    );
}
use crate::src::platform::libc_bindings::{
    clock_gettime, free, gmtime_r, localtime, memcpy, strftime, strlcat, strlen, time,
};
pub use crate::src::platform::libc_bindings::{
    __suseconds_t, __syscall_slong_t, __time_t, size_t, time_t,
    CLOCK_REALTIME, timespec, timeval, tm, u_char, u_int, u_short,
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
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_clock_mode_data {
    pub screen: screen,
    pub tim: time_t,
    pub timer: event,
}
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_FLAG_NOPALETTE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut window_clock_mode: window_mode = window_mode {
    name: b"clock-mode\0".as_ptr() as *const ::core::ffi::c_char,
    default_format: ::core::ptr::null::<::core::ffi::c_char>(),
    flags: 0,
    init: Some(
        window_clock_init
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut cmdq_item,
                *mut cmd_find_state,
                *mut args,
            ) -> *mut screen,
    ),
    free: Some(window_clock_free as unsafe extern "C" fn(*mut window_mode_entry) -> ()),
    resize: Some(
        window_clock_resize
            as unsafe extern "C" fn(*mut window_mode_entry, u_int, u_int) -> (),
    ),
    update: None,
    style_changed: None,
    key: Some(
        window_clock_key
            as unsafe extern "C" fn(
                *mut window_mode_entry,
                *mut client,
                *mut session,
                *mut winlink,
                key_code,
                *mut mouse_event,
            ) -> (),
    ),
    key_table: None,
    command: None,
    formats: None,
    get_screen: None,
};
#[unsafe(no_mangle)]
pub static mut window_clock_table: [[[::core::ffi::c_char; 5]; 5]; 14] = [
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
        ],
    ],
    [
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
        [
            1 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            0 as ::core::ffi::c_char,
            1 as ::core::ffi::c_char,
        ],
    ],
];
unsafe extern "C" fn window_clock_start_timer(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_clock_mode_data = (*wme).data
        as *mut window_clock_mode_data;
    let mut tv: timeval = timeval { tv_sec: 0, tv_usec: 0 };
    let mut ts: timespec = timespec { tv_sec: 0, tv_nsec: 0 };
    let mut delay: ::core::ffi::c_long = 0;
    clock_gettime(CLOCK_REALTIME, &raw mut ts);
    delay = (1000000 as __syscall_slong_t - ts.tv_nsec / 1000 as __syscall_slong_t)
        as ::core::ffi::c_long;
    tv.tv_sec = (delay / 1000000 as ::core::ffi::c_long) as __time_t;
    tv.tv_usec = (delay % 1000000 as ::core::ffi::c_long) as __suseconds_t;
    if tv.tv_sec < 0 as __time_t
        || tv.tv_sec == 0 as __time_t && tv.tv_usec <= 0 as __suseconds_t
    {
        tv.tv_sec = 1 as __time_t;
        tv.tv_usec = 0 as __suseconds_t;
    }
    event_add(&raw mut (*data).timer, &raw mut tv);
}
unsafe extern "C" fn window_clock_timer_callback(
    _fd: ::core::ffi::c_int,
    _events: ::core::ffi::c_short,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut wme: *mut window_mode_entry = arg as *mut window_mode_entry;
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_clock_mode_data = (*wme).data
        as *mut window_clock_mode_data;
    let mut now: tm = tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
    };
    let mut then: tm = tm {
        tm_sec: 0,
        tm_min: 0,
        tm_hour: 0,
        tm_mday: 0,
        tm_mon: 0,
        tm_year: 0,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: 0,
        tm_gmtoff: 0,
        tm_zone: ::core::ptr::null::<::core::ffi::c_char>(),
    };
    let mut t: time_t = 0;
    event_del(&raw mut (*data).timer);
    t = time(::core::ptr::null_mut::<time_t>());
    gmtime_r(&raw mut t, &raw mut now);
    gmtime_r(&raw mut (*data).tim, &raw mut then);
    if now.tm_sec != then.tm_sec {
        (*data).tim = t;
        window_clock_draw_screen(wme);
        (*wp).flags |= PANE_REDRAW;
    }
    window_clock_start_timer(wme);
}
unsafe extern "C" fn window_clock_init(
    mut wme: *mut window_mode_entry,
    _item: *mut cmdq_item,
    _fs: *mut cmd_find_state,
    _args: *mut args,
) -> *mut screen {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut data: *mut window_clock_mode_data = ::core::ptr::null_mut::<
        window_clock_mode_data,
    >();
    let mut s: *mut screen = ::core::ptr::null_mut::<screen>();
    data = xcalloc(1 as size_t, ::core::mem::size_of::<window_clock_mode_data>())
        as *mut window_clock_mode_data;
    (*wme).data = data as *mut ::core::ffi::c_void;
    (*data).tim = time(::core::ptr::null_mut::<time_t>());
    event_set(
        &raw mut (*data).timer,
        -1 as ::core::ffi::c_int,
        0 as ::core::ffi::c_short,
        Some(
            window_clock_timer_callback
                as unsafe extern "C" fn(
                    ::core::ffi::c_int,
                    ::core::ffi::c_short,
                    *mut ::core::ffi::c_void,
                ) -> (),
        ),
        wme as *mut ::core::ffi::c_void,
    );
    window_clock_start_timer(wme);
    s = &raw mut (*data).screen;
    screen_init(s, (*(*wp).base.grid).sx, (*(*wp).base.grid).sy, 0 as u_int);
    (*s).mode &= !MODE_CURSOR;
    window_clock_draw_screen(wme);
    return s;
}
unsafe extern "C" fn window_clock_free(mut wme: *mut window_mode_entry) {
    let mut data: *mut window_clock_mode_data = (*wme).data
        as *mut window_clock_mode_data;
    event_release(&raw mut (*data).timer);
    screen_free(&raw mut (*data).screen);
    free(data as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn window_clock_resize(
    mut wme: *mut window_mode_entry,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut data: *mut window_clock_mode_data = (*wme).data
        as *mut window_clock_mode_data;
    let mut s: *mut screen = &raw mut (*data).screen;
    screen_resize(s, sx, sy, 0 as ::core::ffi::c_int);
    window_clock_draw_screen(wme);
}
unsafe extern "C" fn window_clock_key(
    mut wme: *mut window_mode_entry,
    _c: *mut client,
    _s: *mut session,
    _wl: *mut winlink,
    _key: key_code,
    _m: *mut mouse_event,
) {
    window_pane_reset_mode((*wme).wp);
}
unsafe extern "C" fn window_clock_draw_screen(mut wme: *mut window_mode_entry) {
    let mut wp: *mut window_pane = (*wme).wp;
    let mut w: *mut window = (*wp).window;
    let mut data: *mut window_clock_mode_data = (*wme).data
        as *mut window_clock_mode_data;
    let mut ctx: screen_write_ctx = screen_write_ctx {
        wp: ::core::ptr::null_mut::<window_pane>(),
        s: ::core::ptr::null_mut::<screen>(),
        flags: 0,
        init_ctx_cb: None,
        arg: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        item: ::core::ptr::null_mut::<screen_write_citem>(),
        scrolled: 0,
        bg: 0,
    };
    let mut colour: ::core::ffi::c_int = 0;
    let mut style: ::core::ffi::c_int = 0;
    let mut s: *mut screen = &raw mut (*data).screen;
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
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut tim: [::core::ffi::c_char; 64] = [0; 64];
    let mut ptr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    let mut t: time_t = 0;
    let mut tm: *mut tm = ::core::ptr::null_mut::<tm>();
    let mut i: u_int = 0;
    let mut j: u_int = 0;
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut idx: u_int = 0;
    ft = format_create_defaults(
        ::core::ptr::null_mut::<cmdq_item>(),
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        wp,
    );
    style_apply(
        &raw mut gc,
        (*w).options,
        b"clock-mode-colour\0".as_ptr() as *const ::core::ffi::c_char,
        ft,
    );
    format_free(ft);
    colour = gc.fg;
    style = options_get_number(
        (*w).options,
        b"clock-mode-style\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    screen_write_start(&raw mut ctx, s);
    t = time(::core::ptr::null_mut::<time_t>());
    tm = localtime(&raw mut t) as *mut tm;
    if style == 0 as ::core::ffi::c_int || style == 2 as ::core::ffi::c_int {
        if style == 2 as ::core::ffi::c_int {
            strftime(
                &raw mut tim as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                b"%l:%M:%S \0".as_ptr() as *const ::core::ffi::c_char,
                localtime(&raw mut t),
            );
        } else {
            strftime(
                &raw mut tim as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                b"%l:%M \0".as_ptr() as *const ::core::ffi::c_char,
                localtime(&raw mut t),
            );
        }
        if (*tm).tm_hour >= 12 as ::core::ffi::c_int {
            strlcat(
                &raw mut tim as *mut ::core::ffi::c_char,
                b"PM\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            );
        } else {
            strlcat(
                &raw mut tim as *mut ::core::ffi::c_char,
                b"AM\0".as_ptr() as *const ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            );
        }
    } else if style == 3 as ::core::ffi::c_int {
        strftime(
            &raw mut tim as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            b"%H:%M:%S\0".as_ptr() as *const ::core::ffi::c_char,
            tm as *const tm,
        );
    } else {
        strftime(
            &raw mut tim as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
            b"%H:%M\0".as_ptr() as *const ::core::ffi::c_char,
            tm as *const tm,
        );
    }
    screen_write_clearscreen(&raw mut ctx, 8 as u_int);
    if ((*(*s).grid).sx as size_t)
        < (6 as size_t).wrapping_mul(strlen(&raw mut tim as *mut ::core::ffi::c_char))
        || (*(*s).grid).sy < 6 as u_int
    {
        if (*(*s).grid).sx as size_t >= strlen(&raw mut tim as *mut ::core::ffi::c_char)
            && (*(*s).grid).sy != 0 as u_int
        {
            x = ((*(*s).grid).sx.wrapping_div(2 as u_int) as size_t)
                .wrapping_sub(
                    strlen(&raw mut tim as *mut ::core::ffi::c_char)
                        .wrapping_div(2 as size_t),
                ) as u_int;
            y = (*(*s).grid).sy.wrapping_div(2 as u_int);
            screen_write_cursormove(
                &raw mut ctx,
                x as ::core::ffi::c_int,
                y as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            memcpy(
                &raw mut gc as *mut ::core::ffi::c_void,
                &raw const grid_default_cell as *const ::core::ffi::c_void,
                ::core::mem::size_of::<grid_cell>(),
            );
            gc.flags = (gc.flags as ::core::ffi::c_int | GRID_FLAG_NOPALETTE) as u_char;
            gc.fg = colour;
            screen_write_puts(
                &raw mut ctx,
                &raw mut gc,
                b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                &raw mut tim as *mut ::core::ffi::c_char,
            );
        }
        screen_write_stop(&raw mut ctx);
        return;
    }
    x = ((*(*s).grid).sx.wrapping_div(2 as u_int) as size_t)
        .wrapping_sub(
            (3 as size_t).wrapping_mul(strlen(&raw mut tim as *mut ::core::ffi::c_char)),
        ) as u_int;
    y = (*(*s).grid).sy.wrapping_div(2 as u_int).wrapping_sub(3 as u_int);
    memcpy(
        &raw mut gc as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    gc.flags = (gc.flags as ::core::ffi::c_int | GRID_FLAG_NOPALETTE) as u_char;
    gc.bg = colour;
    gc.fg = colour;
    ptr = &raw mut tim as *mut ::core::ffi::c_char;
    while *ptr as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        's_166: {
            if *ptr as ::core::ffi::c_int >= '0' as ::core::ffi::c_int
                && *ptr as ::core::ffi::c_int <= '9' as ::core::ffi::c_int
            {
                idx = (*ptr as ::core::ffi::c_int - '0' as ::core::ffi::c_int) as u_int;
            } else if *ptr as ::core::ffi::c_int == ':' as ::core::ffi::c_int {
                idx = 10 as u_int;
            } else if *ptr as ::core::ffi::c_int == 'A' as ::core::ffi::c_int {
                idx = 11 as u_int;
            } else if *ptr as ::core::ffi::c_int == 'P' as ::core::ffi::c_int {
                idx = 12 as u_int;
            } else if *ptr as ::core::ffi::c_int == 'M' as ::core::ffi::c_int {
                idx = 13 as u_int;
            } else {
                x = x.wrapping_add(6 as u_int);
                break 's_166;
            }
            j = 0 as u_int;
            while j < 5 as u_int {
                i = 0 as u_int;
                while i < 5 as u_int {
                    screen_write_cursormove(
                        &raw mut ctx,
                        x.wrapping_add(i) as ::core::ffi::c_int,
                        y.wrapping_add(j) as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    );
                    if window_clock_table[idx as usize][j as usize][i as usize] != 0 {
                        screen_write_putc(&raw mut ctx, &raw mut gc, '#' as u_char);
                    }
                    i = i.wrapping_add(1);
                }
                j = j.wrapping_add(1);
            }
            x = x.wrapping_add(6 as u_int);
        }
        ptr = ptr.offset(1);
    }
    screen_write_stop(&raw mut ctx);
}
