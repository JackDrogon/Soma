use crate::src::platform::libc_bindings::free;
pub use crate::src::app::server_client::{client, key_event, mouse_event};
pub use crate::src::command::cmd_find::cmd_find_state;
pub use crate::src::terminal::screen::screen;
pub use crate::src::terminal::tty::tty;

pub use crate::src::command::arguments::args;
pub use crate::src::command::cmd_queue::cmdq_item;
pub use crate::src::format::format_tree;
pub use crate::src::command::cmd::cmds;
pub use crate::src::terminal::input::input_request;
pub use crate::src::terminal::tty_term::tty_code;
pub use crate::src::mux::window::{winlink, winlinks, window, window_pane};
pub use crate::src::process::proc::tmuxpeer;
pub use crate::src::mux::session::session;


pub use crate::src::events::payload::event_payload;
pub use crate::src::events::events_sink;

unsafe extern "C" {
    unsafe fn format_create(
        _: *mut client,
        _: *mut cmdq_item,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> *mut format_tree;
    unsafe fn format_free(_: *mut format_tree);
    unsafe fn format_expand(
        _: *mut format_tree,
        _: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn format_defaults(
        _: *mut format_tree,
        _: *mut client,
        _: *mut session,
        _: *mut winlink,
        _: *mut window_pane,
    );
    unsafe fn event_payload_get_string(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn event_payload_print(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn event_payload_get_client(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
    ) -> *mut client;
    unsafe fn event_payload_get_session(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
    ) -> *mut session;
    unsafe fn event_payload_get_window(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
    ) -> *mut window;
    unsafe fn event_payload_get_pane(
        _: *mut event_payload,
        _: *const ::core::ffi::c_char,
    ) -> *mut window_pane;
    unsafe fn events_add_sink(
        _: *const ::core::ffi::c_char,
        _: events_cb,
        _: *mut ::core::ffi::c_void,
    ) -> *mut events_sink;
    static mut clients: clients;
    unsafe fn winlink_find_by_window_id(_: *mut winlinks, _: u_int) -> *mut winlink;
    unsafe fn control_notify_write(_: *mut client, _: *const ::core::ffi::c_char, ...);
}
pub use crate::src::platform::libc_bindings::{
    size_t, timeval, u_char, u_int, u_short, uint64_t,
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
pub struct clients {
    pub tqh_first: *mut client,
    pub tqh_last: *mut *mut client,
}
pub type events_cb = Option<
    unsafe extern "C" fn(
        *const ::core::ffi::c_char,
        *mut event_payload,
        *mut ::core::ffi::c_void,
    ) -> (),
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub name: *const ::core::ffi::c_char,
    pub cb: events_cb,
}
pub use crate::src::platform::libc_bindings::NULL;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
unsafe extern "C" fn control_pane_mode_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    wp = event_payload_get_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char);
    if !wp.is_null() {
        c = clients.tqh_first;
        while !c.is_null() {
            if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
                && !(*c).flags & CLIENT_EXIT as uint64_t != 0
                && !(*c).control_state.is_null()
            {
                control_notify_write(
                    c,
                    b"%%pane-mode-changed %%%u\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id,
                );
            }
            c = (*c).entry.tqe_next;
        }
        return;
    }
    value = event_payload_print(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char);
    if value.is_null() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_write(
                c,
                b"%%pane-mode-changed %s\0".as_ptr() as *const ::core::ffi::c_char,
                value,
            );
        }
        c = (*c).entry.tqe_next;
    }
    free(value as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn control_window_layout_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window = event_payload_get_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
    );
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<
        ::core::ffi::c_char,
    >();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<
        ::core::ffi::c_char,
    >();
    if w.is_null() {
        return;
    }
    template = b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}\0"
        .as_ptr() as *const ::core::ffi::c_char;
    if (*w).winlinks.tqh_first.is_null() || (*w).layout_root.is_null() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()) || (*c).session.is_null())
        {
            s = (*c).session;
            wl = winlink_find_by_window_id(&raw mut (*s).windows, (*w).id);
            if !wl.is_null() {
                ft = format_create(
                    c,
                    ::core::ptr::null_mut::<cmdq_item>(),
                    FORMAT_NONE,
                    0 as ::core::ffi::c_int,
                );
                format_defaults(ft, c, s, wl, ::core::ptr::null_mut::<window_pane>());
                cp = format_expand(ft, template);
                format_free(ft);
                control_notify_write(
                    c,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    cp,
                );
                free(cp as *mut ::core::ffi::c_void);
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_window_pane_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut w: *mut window = event_payload_get_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if w.is_null() || (*w).active.is_null() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_write(
                c,
                b"%%window-pane-changed @%u %%%u\0".as_ptr()
                    as *const ::core::ffi::c_char,
                (*w).id,
                (*(*w).active).id,
            );
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_window_unlinked_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut cs: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window = event_payload_get_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if w.is_null() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()) || (*c).session.is_null())
        {
            cs = (*c).session;
            if !winlink_find_by_window_id(&raw mut (*cs).windows, (*w).id).is_null() {
                control_notify_write(
                    c,
                    b"%%window-close @%u\0".as_ptr() as *const ::core::ffi::c_char,
                    (*w).id,
                );
            } else {
                control_notify_write(
                    c,
                    b"%%unlinked-window-close @%u\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    (*w).id,
                );
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_window_linked_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut cs: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window = event_payload_get_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if w.is_null() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()) || (*c).session.is_null())
        {
            cs = (*c).session;
            if !winlink_find_by_window_id(&raw mut (*cs).windows, (*w).id).is_null() {
                control_notify_write(
                    c,
                    b"%%window-add @%u\0".as_ptr() as *const ::core::ffi::c_char,
                    (*w).id,
                );
            } else {
                control_notify_write(
                    c,
                    b"%%unlinked-window-add @%u\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    (*w).id,
                );
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_window_renamed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut cs: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window = event_payload_get_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if w.is_null() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()) || (*c).session.is_null())
        {
            cs = (*c).session;
            if !winlink_find_by_window_id(&raw mut (*cs).windows, (*w).id).is_null() {
                control_notify_write(
                    c,
                    b"%%window-renamed @%u %s\0".as_ptr() as *const ::core::ffi::c_char,
                    (*w).id,
                    (*w).name,
                );
            } else {
                control_notify_write(
                    c,
                    b"%%unlinked-window-renamed @%u %s\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    (*w).id,
                    (*w).name,
                );
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_client_session_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut cc: *mut client = event_payload_get_client(
        ep,
        b"client\0".as_ptr() as *const ::core::ffi::c_char,
    );
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    if cc.is_null() || (*cc).session.is_null() {
        return;
    }
    s = (*cc).session;
    c = clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()) || (*c).session.is_null())
        {
            if cc == c {
                control_notify_write(
                    c,
                    b"%%session-changed $%u %s\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).id,
                    (*s).name,
                );
            } else {
                control_notify_write(
                    c,
                    b"%%client-session-changed %s $%u %s\0".as_ptr()
                        as *const ::core::ffi::c_char,
                    (*cc).name,
                    (*s).id,
                    (*s).name,
                );
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_client_detached_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut cc: *mut client = event_payload_get_client(
        ep,
        b"client\0".as_ptr() as *const ::core::ffi::c_char,
    );
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if cc.is_null() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_write(
                c,
                b"%%client-detached %s\0".as_ptr() as *const ::core::ffi::c_char,
                (*cc).name,
            );
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_session_renamed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut s: *mut session = event_payload_get_session(
        ep,
        b"session\0".as_ptr() as *const ::core::ffi::c_char,
    );
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if s.is_null() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_write(
                c,
                b"%%session-renamed $%u %s\0".as_ptr() as *const ::core::ffi::c_char,
                (*s).id,
                (*s).name,
            );
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_session_created_cb(
    _name: *const ::core::ffi::c_char,
    _ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = clients.tqh_first;
    while !c.is_null() {
        if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_write(
                c,
                b"%%sessions-changed\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_session_closed_cb(
    _name: *const ::core::ffi::c_char,
    _ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = clients.tqh_first;
    while !c.is_null() {
        if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_write(
                c,
                b"%%sessions-changed\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_session_window_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut s: *mut session = event_payload_get_session(
        ep,
        b"session\0".as_ptr() as *const ::core::ffi::c_char,
    );
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if s.is_null() || (*s).curw.is_null() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_write(
                c,
                b"%%session-window-changed $%u @%u\0".as_ptr()
                    as *const ::core::ffi::c_char,
                (*s).id,
                (*(*(*s).curw).window).id,
            );
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_paste_buffer_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut pbname: *const ::core::ffi::c_char = event_payload_get_string(
        ep,
        b"paste_buffer\0".as_ptr() as *const ::core::ffi::c_char,
    );
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if pbname.is_null() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_write(
                c,
                b"%%paste-buffer-changed %s\0".as_ptr() as *const ::core::ffi::c_char,
                pbname,
            );
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_paste_buffer_deleted_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut pbname: *const ::core::ffi::c_char = event_payload_get_string(
        ep,
        b"paste_buffer\0".as_ptr() as *const ::core::ffi::c_char,
    );
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if pbname.is_null() {
        return;
    }
    c = clients.tqh_first;
    while !c.is_null() {
        if !c.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_write(
                c,
                b"%%paste-buffer-deleted %s\0".as_ptr() as *const ::core::ffi::c_char,
                pbname,
            );
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_build_events() {
    static mut events: [C2Rust_Unnamed_35; 14] = [
        C2Rust_Unnamed_35 {
            name: b"pane-mode-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_pane_mode_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_window_layout_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"window-pane-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_window_pane_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_window_unlinked_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"window-linked\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_window_linked_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"window-renamed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_window_renamed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"client-session-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_client_session_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"client-detached\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_client_detached_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"session-renamed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_session_renamed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"session-created\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_session_created_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"session-closed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_session_closed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"session-window-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_session_window_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"paste-buffer-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_paste_buffer_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"paste-buffer-deleted\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_paste_buffer_deleted_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
    ];
    let mut i: u_int = 0;
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[C2Rust_Unnamed_35; 14]>()
            .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_35>())
    {
        events_add_sink(events[i as usize].name, events[i as usize].cb, NULL);
        i = i.wrapping_add(1);
    }
}
