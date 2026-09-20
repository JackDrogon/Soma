pub use crate::app::server_client::{client, key_event, mouse_event};
pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::libc_bindings::{environ, fnmatch, free, getpid, setenv, vasprintf};
pub use crate::terminal::screen::screen;
pub use crate::terminal::tty::tty;
use std::collections::BTreeMap;
use std::ffi::{CStr, CString};

pub use crate::command::arguments::args;
pub use crate::command::cmd::cmds;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::config::options::options;
pub use crate::format::format_tree;
pub use crate::mux::session::session;
pub use crate::mux::window::{window_pane, winlink};
pub use crate::process::proc::tmuxpeer;
pub use crate::terminal::input::input_request;
pub use crate::terminal::tty_term::tty_code;

pub use crate::config::options::options_entry;

pub use crate::config::options::options_array_item;

unsafe extern "C" {
    /// Opaque environment handle. Storage lives in `EnvironInner`.
    pub type environ;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xvasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::VaList,
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    static mut global_environ: *mut environ;
    static mut socket_path: *const ::core::ffi::c_char;
    unsafe fn getversion() -> *const ::core::ffi::c_char;
    unsafe fn options_get(_: *mut options, _: *const ::core::ffi::c_char) -> *mut options_entry;
    unsafe fn options_array_first(_: *mut options_entry) -> *mut options_array_item;
    unsafe fn options_array_next(_: *mut options_array_item) -> *mut options_array_item;
    unsafe fn options_array_item_value(_: *mut options_array_item) -> *mut options_value;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::platform::libc_bindings::{size_t, timeval, u_char, u_int, u_short};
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

/// Private environment storage. Cross-module code only holds `*mut environ`.
struct EnvironInner {
    entries: BTreeMap<CString, Entry>,
}

struct Entry {
    value: Option<CString>,
    flags: ::core::ffi::c_int,
}

#[inline]
unsafe fn environ_inner<'a>(env: *mut environ) -> &'a mut EnvironInner {
    &mut *(env as *mut EnvironInner)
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
    pub entry: C2Rust_Unnamed_23,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_23 {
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
    pub entry: C2Rust_Unnamed_29,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_29 {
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
    pub entry: C2Rust_Unnamed_30,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_30 {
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
    pub entry: C2Rust_Unnamed_31,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_31 {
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
    pub entry: C2Rust_Unnamed_32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_32 {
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
    pub entry: C2Rust_Unnamed_33,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_33 {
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
pub const ENVIRON_HIDDEN: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;

#[derive(Clone, Copy)]
pub(crate) enum EnvironmentValue {
    Cleared,
    Value(*const ::core::ffi::c_char),
}

#[derive(Clone, Copy)]
pub(crate) struct EnvironmentEntryView {
    name: *const ::core::ffi::c_char,
    value: EnvironmentValue,
    flags: ::core::ffi::c_int,
}

impl EnvironmentEntryView {
    pub(crate) fn name(self) -> *const ::core::ffi::c_char {
        self.name
    }

    pub(crate) fn value(self) -> EnvironmentValue {
        self.value
    }

    pub(crate) fn is_hidden(self) -> bool {
        self.flags & ENVIRON_HIDDEN != 0
    }

    pub(crate) fn flags(self) -> ::core::ffi::c_int {
        self.flags
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_create() -> *mut environ {
    Box::into_raw(Box::new(EnvironInner {
        entries: BTreeMap::new(),
    })) as *mut environ
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_free(env: *mut environ) {
    if env.is_null() {
        return;
    }
    drop(Box::from_raw(env as *mut EnvironInner));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_copy(srcenv: *mut environ, dstenv: *mut environ) {
    if std::ptr::addr_eq(srcenv, dstenv) {
        return;
    }
    let src = environ_inner(srcenv);
    let dst = environ_inner(dstenv);
    for (name, source) in &src.entries {
        if let Some(value) = &source.value {
            dst.entries.insert(
                name.clone(),
                Entry {
                    value: Some(value.clone()),
                    flags: source.flags,
                },
            );
        } else if let Some(destination) = dst.entries.get_mut(name.as_c_str()) {
            destination.value = None;
        } else {
            dst.entries.insert(
                name.clone(),
                Entry {
                    value: None,
                    flags: 0,
                },
            );
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_set(
    env: *mut environ,
    name: *const ::core::ffi::c_char,
    flags: ::core::ffi::c_int,
    fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut formatted = ::core::ptr::null_mut();
    xvasprintf(&raw mut formatted, fmt, c2rust_args.clone());
    let value = CStr::from_ptr(formatted).to_owned();
    free(formatted.cast());

    let name = CStr::from_ptr(name);
    if let Some(entry) = environ_inner(env).entries.get_mut(name) {
        entry.value = Some(value);
        entry.flags = flags;
    } else {
        environ_inner(env).entries.insert(
            name.to_owned(),
            Entry {
                value: Some(value),
                flags,
            },
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_clear(env: *mut environ, name: *const ::core::ffi::c_char) {
    let name = CStr::from_ptr(name);
    if let Some(entry) = environ_inner(env).entries.get_mut(name) {
        entry.value = None;
    } else {
        environ_inner(env).entries.insert(
            name.to_owned(),
            Entry {
                value: None,
                flags: 0,
            },
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_put(
    env: *mut environ,
    var: *const ::core::ffi::c_char,
    flags: ::core::ffi::c_int,
) {
    let variable = CStr::from_ptr(var).to_bytes();
    let Some(separator) = variable.iter().position(|byte| *byte == b'=') else {
        return;
    };
    let name = CString::new(&variable[..separator]).unwrap();
    let value = CString::new(&variable[separator + 1..]).unwrap();
    environ_inner(env).entries.insert(
        name,
        Entry {
            value: Some(value),
            flags,
        },
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_unset(env: *mut environ, name: *const ::core::ffi::c_char) {
    environ_inner(env).entries.remove(CStr::from_ptr(name));
}

pub(crate) unsafe fn set_value(
    env: *mut environ,
    name: *const ::core::ffi::c_char,
    value: *const ::core::ffi::c_char,
    hidden: bool,
) {
    let flags = if hidden { ENVIRON_HIDDEN } else { 0 };
    environ_set(
        env,
        name,
        flags,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        value,
    );
}

pub(crate) unsafe fn clear_value(env: *mut environ, name: *const ::core::ffi::c_char) {
    environ_clear(env, name);
}

pub(crate) unsafe fn remove(env: *mut environ, name: *const ::core::ffi::c_char) {
    environ_unset(env, name);
}

pub(crate) unsafe fn put(env: *mut environ, variable: *const ::core::ffi::c_char, hidden: bool) {
    let flags = if hidden { ENVIRON_HIDDEN } else { 0 };
    environ_put(env, variable, flags);
}

fn entry_view(name: &CString, entry: &Entry) -> EnvironmentEntryView {
    let value = entry
        .value
        .as_ref()
        .map_or(EnvironmentValue::Cleared, |value| {
            EnvironmentValue::Value(value.as_ptr())
        });
    EnvironmentEntryView {
        name: name.as_ptr(),
        value,
        flags: entry.flags,
    }
}

pub(crate) unsafe fn find_entry(
    env: *mut environ,
    name: *const ::core::ffi::c_char,
) -> Option<EnvironmentEntryView> {
    environ_inner(env)
        .entries
        .get_key_value(CStr::from_ptr(name))
        .map(|(name, entry)| entry_view(name, entry))
}

pub(crate) unsafe fn visit_entries(env: *mut environ, mut visit: impl FnMut(EnvironmentEntryView)) {
    for (name, entry) in &environ_inner(env).entries {
        visit(entry_view(name, entry));
    }
}

pub(crate) unsafe fn snapshot(env: *mut environ) -> Vec<EnvironmentEntryView> {
    let mut entries = Vec::new();
    visit_entries(env, |entry| entries.push(entry));
    entries
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_update(oo: *mut options, src: *mut environ, dst: *mut environ) {
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    let mut a: *mut options_array_item = ::core::ptr::null_mut::<options_array_item>();
    let mut ov: *mut options_value = ::core::ptr::null_mut::<options_value>();
    let mut found: ::core::ffi::c_int = 0;
    o = options_get(
        oo,
        b"update-environment\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if o.is_null() {
        return;
    }
    let source = &environ_inner(src).entries;
    a = options_array_first(o);
    while !a.is_null() {
        ov = options_array_item_value(a);
        found = 0 as ::core::ffi::c_int;
        for (name, entry) in source {
            if fnmatch((*ov).string, name.as_ptr(), 0 as ::core::ffi::c_int) == 0 {
                let value = entry
                    .value
                    .as_ref()
                    .map_or(::core::ptr::null(), |value| value.as_ptr());
                environ_set(
                    dst,
                    name.as_ptr(),
                    0 as ::core::ffi::c_int,
                    b"%s\0".as_ptr() as *const ::core::ffi::c_char,
                    value,
                );
                found = 1 as ::core::ffi::c_int;
            }
        }
        if found == 0 {
            environ_clear(dst, (*ov).string);
        }
        a = options_array_next(a);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_push(env: *mut environ) {
    environ = xcalloc(
        1 as size_t,
        ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
    ) as *mut *mut ::core::ffi::c_char;
    for (name, entry) in &environ_inner(env).entries {
        if let Some(value) = &entry.value {
            if !name.as_bytes().is_empty() && entry.flags & ENVIRON_HIDDEN == 0 {
                setenv(name.as_ptr(), value.as_ptr(), 1 as ::core::ffi::c_int);
            }
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_log(
    env: *mut environ,
    fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut ap: ::core::ffi::VaList;
    let mut prefix: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    ap = c2rust_args.clone();
    vasprintf(&raw mut prefix, fmt, ap.clone());
    for (name, entry) in &environ_inner(env).entries {
        if let Some(value) = &entry.value {
            if !name.as_bytes().is_empty() {
                log_debug(
                    b"%s%s=%s\0".as_ptr() as *const ::core::ffi::c_char,
                    prefix,
                    name.as_ptr(),
                    value.as_ptr(),
                );
            }
        }
    }
    free(prefix as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn environ_for_session(
    mut s: *mut session,
    mut no_TERM: ::core::ffi::c_int,
) -> *mut environ {
    let mut env: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut idx: ::core::ffi::c_int = 0;
    env = environ_create() as *mut environ;
    environ_copy(global_environ, env);
    if !s.is_null() {
        environ_copy((*s).environ, env);
    }
    if no_TERM == 0 {
        value = options_get_string(
            global_options,
            b"default-terminal\0".as_ptr() as *const ::core::ffi::c_char,
        );
        environ_set(
            env,
            b"TERM\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            value,
        );
        environ_set(
            env,
            b"TERM_PROGRAM\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            b"tmux\0".as_ptr() as *const ::core::ffi::c_char,
        );
        environ_set(
            env,
            b"TERM_PROGRAM_VERSION\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            getversion(),
        );
        environ_set(
            env,
            b"COLORTERM\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
            b"truecolor\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if !s.is_null() {
        idx = (*s).id.get() as ::core::ffi::c_int;
    } else {
        idx = -1 as ::core::ffi::c_int;
    }
    environ_set(
        env,
        b"TMUX\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
        b"%s,%ld,%d\0".as_ptr() as *const ::core::ffi::c_char,
        socket_path,
        getpid() as ::core::ffi::c_long,
        idx,
    );
    return env;
}

#[cfg(test)]
mod rust_api_tests {
    use super::*;

    #[test]
    fn raw_bytes_order_tri_state_and_exact_flags_are_preserved() {
        unsafe {
            let env = environ_create();
            environ_set(env, c"z".as_ptr(), 9, c"%s".as_ptr(), c"last".as_ptr());
            environ_clear(env, c"a\x7f".as_ptr());
            environ_set(
                env,
                b"a\xff\0".as_ptr().cast(),
                0x1234,
                c"%s".as_ptr(),
                b"value-\xfe\0".as_ptr().cast::<::core::ffi::c_char>(),
            );
            environ_set(env, c"a".as_ptr(), -7, c"%s".as_ptr(), c"".as_ptr());

            let mut actual = Vec::new();
            visit_entries(env, |entry| {
                let name = CStr::from_ptr(entry.name()).to_bytes().to_vec();
                let value = match entry.value() {
                    EnvironmentValue::Cleared => None,
                    EnvironmentValue::Value(value) => {
                        Some(CStr::from_ptr(value).to_bytes().to_vec())
                    }
                };
                actual.push((name, value, entry.flags()));
            });

            assert_eq!(
                actual,
                [
                    (b"a".to_vec(), Some(Vec::new()), -7),
                    (b"a\x7f".to_vec(), None, 0),
                    (b"a\xff".to_vec(), Some(b"value-\xfe".to_vec()), 0x1234),
                    (b"z".to_vec(), Some(b"last".to_vec()), 9),
                ]
            );
            environ_free(env);
        }
    }

    #[test]
    fn copy_overlays_values_and_preserves_destination_flags_for_cleared_entries() {
        unsafe {
            let source = environ_create();
            let destination = environ_create();
            environ_set(
                source,
                c"VALUE".as_ptr(),
                1,
                c"%s".as_ptr(),
                c"old".as_ptr(),
            );
            environ_set(
                source,
                c"VALUE".as_ptr(),
                0x2345,
                c"%s".as_ptr(),
                c"new".as_ptr(),
            );
            environ_set(
                source,
                c"KEEP_FLAGS".as_ptr(),
                0x55,
                c"%s".as_ptr(),
                c"source".as_ptr(),
            );
            environ_clear(source, c"KEEP_FLAGS".as_ptr());
            environ_clear(source, c"NEW_CLEAR".as_ptr());
            environ_set(
                destination,
                c"KEEP_FLAGS".as_ptr(),
                0x77,
                c"%s".as_ptr(),
                c"destination".as_ptr(),
            );

            environ_copy(source, destination);

            let value = find_entry(destination, c"VALUE".as_ptr()).unwrap();
            assert_eq!(value.flags(), 0x2345);
            let EnvironmentValue::Value(value_pointer) = value.value() else {
                panic!("copied value was cleared");
            };
            assert_eq!(CStr::from_ptr(value_pointer).to_bytes(), b"new");

            let kept = find_entry(destination, c"KEEP_FLAGS".as_ptr()).unwrap();
            assert!(matches!(kept.value(), EnvironmentValue::Cleared));
            assert_eq!(kept.flags(), 0x77);

            let new_clear = find_entry(destination, c"NEW_CLEAR".as_ptr()).unwrap();
            assert!(matches!(new_clear.value(), EnvironmentValue::Cleared));
            assert_eq!(new_clear.flags(), 0);

            environ_free(source);
            environ_free(destination);
        }
    }

    #[test]
    fn put_splits_at_first_equals_and_ignores_missing_separator() {
        unsafe {
            let env = environ_create();
            environ_put(env, c"NAME=one=two".as_ptr(), 0x2468);
            environ_put(env, c"EMPTY=".as_ptr(), -3);
            environ_put(env, c"IGNORED".as_ptr(), 99);

            let name = find_entry(env, c"NAME".as_ptr()).unwrap();
            assert_eq!(name.flags(), 0x2468);
            let EnvironmentValue::Value(value) = name.value() else {
                panic!("put value was cleared");
            };
            assert_eq!(CStr::from_ptr(value).to_bytes(), b"one=two");

            let empty = find_entry(env, c"EMPTY".as_ptr()).unwrap();
            assert_eq!(empty.flags(), -3);
            let EnvironmentValue::Value(value) = empty.value() else {
                panic!("empty put value was cleared");
            };
            assert_eq!(CStr::from_ptr(value).to_bytes(), b"");
            assert!(find_entry(env, c"IGNORED".as_ptr()).is_none());

            environ_free(env);
            environ_free(::core::ptr::null_mut());
        }
    }
}
