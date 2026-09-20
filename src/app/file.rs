pub use crate::app::server_client::{client, key_event, mouse_event};
use crate::app::server_client::{server_client_get_cwd, server_client_unref};
pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::libc_bindings::{
    __errno_location, close, dup, fclose, ferror, fopen, fread, free, fwrite, memcpy, open, strcmp,
    strlen, strncmp,
};
pub use crate::terminal::screen::screen;
pub use crate::terminal::tty::tty;
use std::collections::{BTreeMap, VecDeque};
use std::ops::Bound;

use crate::platform::opaque::OpaqueBox;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};

use nix::unistd::{read as fd_read, write as fd_write};
use tokio::sync::watch;

use crate::app::driver::IoContext;
use crate::app::file_driver::{
    FileDriverEvent, FileOutputSender, FileTaskMode, FileTransport, file_output_channel,
};
use crate::runtime::fd::{FdClass, classify};
use crate::runtime::flow::{ResourceEpoch, ResourceFlowProducer};
use crate::runtime::identity::ResourceId;
use crate::runtime::io::{
    IoTaskKind, ModelLink, QuiesceIntent, TaskMetadata, UnregisteredResource,
};

pub use crate::command::arguments::args;
pub use crate::command::cmd::cmds;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::format_tree;
pub use crate::ipc::imsg::imsg;
pub use crate::mux::session::session;
pub use crate::mux::window::{window_pane, winlink};
use crate::process::proc::proc_send;
pub use crate::process::proc::{msgtype, tmuxpeer};
pub use crate::terminal::input::input_request;
pub use crate::terminal::tty_term::tty_code;

unsafe extern "C" {
    #[link_name = "soma_evbuffer_new"]
    unsafe fn evbuffer_new() -> *mut evbuffer;
    #[link_name = "soma_evbuffer_free"]
    unsafe fn evbuffer_free(buf: *mut evbuffer);
    #[link_name = "soma_evbuffer_get_length"]
    unsafe fn evbuffer_get_length(buf: *const evbuffer) -> size_t;
    #[link_name = "soma_evbuffer_add"]
    unsafe fn evbuffer_add(
        buf: *mut evbuffer,
        data: *const ::core::ffi::c_void,
        datlen: size_t,
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_evbuffer_add_vprintf"]
    unsafe fn evbuffer_add_vprintf(
        buf: *mut evbuffer,
        fmt: *const ::core::ffi::c_char,
        ap: ::core::ffi::VaList,
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_evbuffer_drain"]
    unsafe fn evbuffer_drain(buf: *mut evbuffer, len: size_t) -> ::core::ffi::c_int;
    #[link_name = "soma_evbuffer_pullup"]
    unsafe fn evbuffer_pullup(buf: *mut evbuffer, size: ssize_t) -> *mut ::core::ffi::c_uchar;
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xrealloc(_: *mut ::core::ffi::c_void, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn find_home() -> *const ::core::ffi::c_char;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::platform::libc_bindings::{
    FILE, size_t, ssize_t, timeval, u_char, u_int, u_short, uint32_t, uint64_t,
};
pub use crate::runtime::{evbuffer, event};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct ibuf {
    pub entry: C2Rust_Unnamed_10,
    pub buf: *mut ::core::ffi::c_uchar,
    pub size: size_t,
    pub max: size_t,
    pub wpos: size_t,
    pub rpos: size_t,
    pub fd: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_10 {
    pub tqe_next: *mut ibuf,
    pub tqe_prev: *mut *mut ibuf,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct imsg_hdr {
    pub r#type: uint32_t,
    pub len: uint32_t,
    pub peerid: uint32_t,
    pub pid: uint32_t,
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_read_open {
    pub stream: ::core::ffi::c_int,
    pub fd: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_read_data {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_read_done {
    pub stream: ::core::ffi::c_int,
    pub error: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_read_cancel {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_open {
    pub stream: ::core::ffi::c_int,
    pub fd: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_data {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_ready {
    pub stream: ::core::ffi::c_int,
    pub error: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_close {
    pub stream: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_write_done {
    pub stream: ::core::ffi::c_int,
    pub error: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct client_files {
    pub rbh_root: *mut client_file,
}
#[repr(C)]
pub struct client_file {
    pub c: *mut client,
    pub peer: *mut tmuxpeer,
    pub tree: *mut client_files,
    pub references: ::core::ffi::c_int,
    pub stream: ::core::ffi::c_int,
    pub path: *mut ::core::ffi::c_char,
    pub buffer: *mut evbuffer,
    pub error: ::core::ffi::c_int,
    pub closed: ::core::ffi::c_int,
    pub cb: client_file_cb,
    pub data: *mut ::core::ffi::c_void,
    pub entry: C2Rust_Unnamed_12,
    // Behind OpaqueBox: generated extern declarations still reference
    // client_file by pointer, so its native I/O state keeps a C-safe layout.
    native: OpaqueBox<Option<ClientFileIo>>,
    done_pending: bool,
    push_pending: bool,
}

enum ClientFileIo {
    ImmediateRead {
        resource: ResourceId,
    },
    ImmediateWrite {
        resource: ResourceId,
        pending: VecDeque<(Vec<u8>, usize)>,
        close_requested: bool,
    },
    PollableRead {
        resource: ResourceId,
        source: ResourceEpoch,
        cancel: watch::Sender<bool>,
    },
    PollableWrite {
        resource: ResourceId,
        source: ResourceEpoch,
        output: Option<FileOutputSender>,
        cancel: watch::Sender<bool>,
        // Chunks the bounded task channel could not take yet; flushed on every
        // write progress. `None` output means close was requested.
        backlog: VecDeque<Vec<u8>>,
        close_requested: bool,
        // Bytes accepted but not yet written to the fd; the upstream
        // equivalent is EVBUFFER_LENGTH(cf->event->output).
        unwritten: usize,
    },
}

// Move backlog chunks into the task channel; drop the sender once close was
// requested and nothing is left, so the task sees end-of-output.
unsafe fn file_pollable_write_flush(cf: *mut client_file) {
    let Some(ClientFileIo::PollableWrite {
        output,
        backlog,
        close_requested,
        ..
    }) = (*(*cf).native).as_mut()
    else {
        return;
    };
    let Some(sender) = output.as_ref() else {
        return;
    };
    while let Some(chunk) = backlog.pop_front() {
        match sender.try_send(chunk) {
            Ok(()) => {}
            Err(tokio::sync::mpsc::error::TrySendError::Full(chunk)) => {
                backlog.push_front(chunk);
                return;
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                (*cf).error = EIO;
                backlog.clear();
                break;
            }
        }
    }
    if *close_requested {
        output.take();
    }
}

impl client_file {
    fn lookup(stream: ::core::ffi::c_int) -> Self {
        Self {
            c: ::core::ptr::null_mut(),
            peer: ::core::ptr::null_mut(),
            tree: ::core::ptr::null_mut(),
            references: 0,
            stream,
            path: ::core::ptr::null_mut(),
            buffer: ::core::ptr::null_mut(),
            error: 0,
            closed: 0,
            cb: None,
            data: ::core::ptr::null_mut(),
            entry: C2Rust_Unnamed_12 {
                rbe_left: ::core::ptr::null_mut(),
                rbe_right: ::core::ptr::null_mut(),
                rbe_parent: ::core::ptr::null_mut(),
                rbe_color: 0,
            },
            native: OpaqueBox::new(None),
            done_pending: false,
            push_pending: false,
        }
    }

    unsafe fn new(
        c: *mut client,
        peer: *mut tmuxpeer,
        tree: *mut client_files,
        stream: ::core::ffi::c_int,
        cb: client_file_cb,
        data: *mut ::core::ffi::c_void,
    ) -> Self {
        let buffer = evbuffer_new();
        if buffer.is_null() {
            fatalx(b"out of memory\0".as_ptr().cast());
        }
        Self {
            c,
            peer,
            tree,
            references: 1,
            stream,
            path: ::core::ptr::null_mut(),
            buffer,
            error: 0,
            closed: 0,
            cb,
            data,
            entry: C2Rust_Unnamed_12 {
                rbe_left: ::core::ptr::null_mut(),
                rbe_right: ::core::ptr::null_mut(),
                rbe_parent: ::core::ptr::null_mut(),
                rbe_color: 0,
            },
            native: OpaqueBox::new(None),
            done_pending: false,
            push_pending: false,
        }
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_12 {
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
    pub c2rust_unnamed: C2Rust_Unnamed_13,
    pub flags: u_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_13 {
    pub offset: u_int,
    pub data: C2Rust_Unnamed_14,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_14 {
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
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{
    E2BIG, EBADF, EINVAL, EIO, ENOMEM, O_APPEND, O_CREAT, O_NONBLOCK, O_RDONLY, O_WRONLY,
    STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO,
};
pub const RB_BLACK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const RB_RED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const EV_TIMEOUT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const EV_READ: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const EV_WRITE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const BEV_EVENT_ERROR: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const EVBUFFER_ERROR: ::core::ffi::c_int = BEV_EVENT_ERROR;
pub const IMSG_HEADER_SIZE: usize = ::core::mem::size_of::<imsg_hdr>();
pub const MAX_IMSGSIZE: ::core::ffi::c_int = 16384 as ::core::ffi::c_int;
pub const CLIENT_ATTACHED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_WRITE_ACK: ::core::ffi::c_ulonglong = 0x4000000000 as ::core::ffi::c_ulonglong;
static mut file_next_stream: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
static mut CLIENT_FILE_TREES: BTreeMap<usize, BTreeMap<::core::ffi::c_int, *mut client_file>> =
    BTreeMap::new();
static mut CLIENT_FILE_OWNER: BTreeMap<usize, usize> = BTreeMap::new();
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_PREV(mut elm: *mut client_file) -> *mut client_file {
    let Some(head) = (*(&raw mut CLIENT_FILE_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut CLIENT_FILE_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range(..(*elm).stream)
        .next_back()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_NEXT(mut elm: *mut client_file) -> *mut client_file {
    let Some(head) = (*(&raw mut CLIENT_FILE_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut CLIENT_FILE_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded((*elm).stream), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_NFIND(
    mut head: *mut client_files,
    mut elm: *mut client_file,
) -> *mut client_file {
    return (*(&raw mut CLIENT_FILE_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.range((*elm).stream..).next().map(|(_, ptr)| *ptr))
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_MINMAX(
    mut head: *mut client_files,
    mut val: ::core::ffi::c_int,
) -> *mut client_file {
    let Some(tree) = (*(&raw mut CLIENT_FILE_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_REMOVE(
    mut head: *mut client_files,
    mut elm: *mut client_file,
) -> *mut client_file {
    (*(&raw mut CLIENT_FILE_OWNER)).remove(&(elm as usize));
    let trees = &raw mut CLIENT_FILE_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&(*elm).stream);
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_INSERT(
    mut head: *mut client_files,
    mut elm: *mut client_file,
) -> *mut client_file {
    let tree = (*(&raw mut CLIENT_FILE_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry((*elm).stream) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut CLIENT_FILE_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<client_file>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn client_files_RB_FIND(
    mut head: *mut client_files,
    mut elm: *mut client_file,
) -> *mut client_file {
    return (*(&raw mut CLIENT_FILE_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&(*elm).stream))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn file_get_path(
    mut c: *mut client,
    mut file: *const ::core::ffi::c_char,
) -> *mut ::core::ffi::c_char {
    let mut home: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut full_path: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if strncmp(
        file,
        b"~/\0".as_ptr() as *const ::core::ffi::c_char,
        2 as size_t,
    ) != 0 as ::core::ffi::c_int
    {
        path = xstrdup(file);
    } else {
        home = find_home();
        if home.is_null() {
            home = b"\0".as_ptr() as *const ::core::ffi::c_char;
        }
        xasprintf(
            &raw mut path,
            b"%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            home,
            file.offset(1 as ::core::ffi::c_int as isize),
        );
    }
    if *path as ::core::ffi::c_int == '/' as ::core::ffi::c_int {
        return path;
    }
    xasprintf(
        &raw mut full_path,
        b"%s/%s\0".as_ptr() as *const ::core::ffi::c_char,
        server_client_get_cwd(c, ::core::ptr::null_mut::<session>()),
        path,
    );
    free(path as *mut ::core::ffi::c_void);
    return full_path;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_cmp(
    mut cf1: *mut client_file,
    mut cf2: *mut client_file,
) -> ::core::ffi::c_int {
    if (*cf1).stream < (*cf2).stream {
        return -1 as ::core::ffi::c_int;
    }
    if (*cf1).stream > (*cf2).stream {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_create_with_peer(
    mut peer: *mut tmuxpeer,
    mut files: *mut client_files,
    mut stream: ::core::ffi::c_int,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) -> *mut client_file {
    let cf = Box::into_raw(Box::new(client_file::new(
        ::core::ptr::null_mut(),
        peer,
        files,
        stream,
        cb,
        cbdata,
    )));
    client_files_RB_INSERT(files, cf);
    return cf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_create_with_client(
    mut c: *mut client,
    mut stream: ::core::ffi::c_int,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) -> *mut client_file {
    if !c.is_null() && (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
        c = ::core::ptr::null_mut::<client>();
    }
    let cf = Box::into_raw(Box::new(client_file::new(
        c,
        ::core::ptr::null_mut(),
        ::core::ptr::null_mut(),
        stream,
        cb,
        cbdata,
    )));
    if !(*cf).c.is_null() {
        (*cf).peer = (*(*cf).c).peer;
        (*cf).tree = &raw mut (*(*cf).c).files;
        client_files_RB_INSERT(&raw mut (*(*cf).c).files, cf);
        (*(*cf).c).references += 1;
    }
    return cf;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_free(mut cf: *mut client_file) {
    (*cf).references -= 1;
    if (*cf).references != 0 as ::core::ffi::c_int {
        return;
    }
    evbuffer_free((*cf).buffer);
    free((*cf).path as *mut ::core::ffi::c_void);
    if !(*cf).tree.is_null() {
        client_files_RB_REMOVE((*cf).tree, cf);
    }
    if !(*cf).c.is_null() {
        server_client_unref((*cf).c);
    }
    drop(Box::from_raw(cf));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_fire_done(mut cf: *mut client_file) {
    // Upstream fires the done callback from a one-shot timer on the next loop
    // turn. It must not ride the cmdq: the waiting command (e.g. source-file)
    // is the one waiting for this callback. Both role loops drain this list.
    (*(&raw mut PENDING_DONE)).push(cf);
}

static mut PENDING_DONE: Vec<*mut client_file> = Vec::new();

pub(crate) unsafe fn file_fire_pending_done() -> bool {
    let pending = ::core::mem::take(&mut *(&raw mut PENDING_DONE));
    let dispatched = !pending.is_empty();
    for cf in pending {
        let c = (*cf).c;
        if let Some(callback) = (*cf).cb
            && ((*cf).closed != 0 || c.is_null() || !(*c).flags & CLIENT_DEAD as uint64_t != 0)
        {
            callback(c, (*cf).path, (*cf).error, 1, (*cf).buffer, (*cf).data);
        }
        file_free(cf);
    }
    dispatched
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_fire_read(mut cf: *mut client_file) {
    if (*cf).cb.is_some() {
        (*cf).cb.expect("non-null function pointer")(
            (*cf).c,
            (*cf).path,
            (*cf).error,
            0 as ::core::ffi::c_int,
            (*cf).buffer,
            (*cf).data,
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_can_print(mut c: *mut client) -> ::core::ffi::c_int {
    if c.is_null()
        || (*c).flags & CLIENT_ATTACHED as uint64_t != 0
        || (*c).flags & CLIENT_DEAD as uint64_t != 0
        || (*c).flags & CLIENT_CONTROL as uint64_t != 0
    {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_print(
    mut c: *mut client,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut ap: ::core::ffi::VaList;
    ap = c2rust_args.clone();
    file_vprint(c, fmt, ap.clone());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_vprint(
    mut c: *mut client,
    mut fmt: *const ::core::ffi::c_char,
    mut ap: ::core::ffi::VaList,
) {
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut msg: msg_write_open = msg_write_open {
        stream: 0,
        fd: 0,
        flags: 0,
    };
    if file_can_print(c) == 0 {
        return;
    }
    find.stream = 1 as ::core::ffi::c_int;
    cf = client_files_RB_FIND(&raw mut (*c).files, &raw mut find);
    if cf.is_null() {
        cf = file_create_with_client(c, 1 as ::core::ffi::c_int, None, NULL);
        (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
        evbuffer_add_vprintf((*cf).buffer, fmt, ap.clone());
        msg.stream = 1 as ::core::ffi::c_int;
        msg.fd = STDOUT_FILENO;
        msg.flags = 0 as ::core::ffi::c_int;
        proc_send(
            (*c).peer,
            msgtype::MSG_WRITE_OPEN,
            -1 as ::core::ffi::c_int,
            &raw mut msg as *const ::core::ffi::c_void,
            ::core::mem::size_of::<msg_write_open>(),
        );
    } else {
        evbuffer_add_vprintf((*cf).buffer, fmt, ap.clone());
        file_push(cf);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_print_buffer(
    mut c: *mut client,
    mut data: *mut ::core::ffi::c_void,
    mut size: size_t,
) {
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut msg: msg_write_open = msg_write_open {
        stream: 0,
        fd: 0,
        flags: 0,
    };
    if file_can_print(c) == 0 {
        return;
    }
    find.stream = 1 as ::core::ffi::c_int;
    cf = client_files_RB_FIND(&raw mut (*c).files, &raw mut find);
    if cf.is_null() {
        cf = file_create_with_client(c, 1 as ::core::ffi::c_int, None, NULL);
        (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
        evbuffer_add((*cf).buffer, data, size);
        msg.stream = 1 as ::core::ffi::c_int;
        msg.fd = STDOUT_FILENO;
        msg.flags = 0 as ::core::ffi::c_int;
        proc_send(
            (*c).peer,
            msgtype::MSG_WRITE_OPEN,
            -1 as ::core::ffi::c_int,
            &raw mut msg as *const ::core::ffi::c_void,
            ::core::mem::size_of::<msg_write_open>(),
        );
    } else {
        evbuffer_add((*cf).buffer, data, size);
        file_push(cf);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_error(
    mut c: *mut client,
    mut fmt: *const ::core::ffi::c_char,
    mut c2rust_args: ...
) {
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut msg: msg_write_open = msg_write_open {
        stream: 0,
        fd: 0,
        flags: 0,
    };
    let mut ap: ::core::ffi::VaList;
    if file_can_print(c) == 0 {
        return;
    }
    ap = c2rust_args.clone();
    find.stream = 2 as ::core::ffi::c_int;
    cf = client_files_RB_FIND(&raw mut (*c).files, &raw mut find);
    if cf.is_null() {
        cf = file_create_with_client(c, 2 as ::core::ffi::c_int, None, NULL);
        (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
        evbuffer_add_vprintf((*cf).buffer, fmt, ap.clone());
        msg.stream = 2 as ::core::ffi::c_int;
        msg.fd = STDERR_FILENO;
        msg.flags = 0 as ::core::ffi::c_int;
        proc_send(
            (*c).peer,
            msgtype::MSG_WRITE_OPEN,
            -1 as ::core::ffi::c_int,
            &raw mut msg as *const ::core::ffi::c_void,
            ::core::mem::size_of::<msg_write_open>(),
        );
    } else {
        evbuffer_add_vprintf((*cf).buffer, fmt, ap.clone());
        file_push(cf);
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write(
    mut c: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut flags: ::core::ffi::c_int,
    mut bdata: *const ::core::ffi::c_void,
    mut bsize: size_t,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) {
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut msg: *mut msg_write_open = ::core::ptr::null_mut::<msg_write_open>();
    let mut msglen: size_t = 0;
    let mut fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let c2rust_fresh0 = file_next_stream;
    file_next_stream += 1;
    let mut stream: u_int = c2rust_fresh0 as u_int;
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut mode: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    '_done: {
        if strcmp(path, b"-\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
            cf = file_create_with_client(c, stream as ::core::ffi::c_int, cb, cbdata);
            (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
            fd = STDOUT_FILENO;
            if c.is_null()
                || (*c).flags & CLIENT_ATTACHED as uint64_t != 0
                || (*c).flags & CLIENT_CONTROL as uint64_t != 0
            {
                (*cf).error = EBADF;
                break '_done;
            }
        } else {
            cf = file_create_with_client(c, stream as ::core::ffi::c_int, cb, cbdata);
            (*cf).path = file_get_path(c, path);
            if c.is_null() || (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
                if flags & O_APPEND != 0 {
                    mode = b"ab\0".as_ptr() as *const ::core::ffi::c_char;
                } else {
                    mode = b"wb\0".as_ptr() as *const ::core::ffi::c_char;
                }
                f = fopen((*cf).path, mode);
                if f.is_null() {
                    (*cf).error = *__errno_location();
                    break '_done;
                } else if fwrite(bdata, 1 as size_t, bsize, f) != bsize {
                    fclose(f);
                    (*cf).error = EIO;
                    break '_done;
                } else {
                    fclose(f);
                    break '_done;
                }
            }
        }
        evbuffer_add((*cf).buffer, bdata, bsize);
        msglen = strlen((*cf).path)
            .wrapping_add(1 as size_t)
            .wrapping_add(::core::mem::size_of::<msg_write_open>());
        if msglen > (MAX_IMSGSIZE as usize).wrapping_sub(IMSG_HEADER_SIZE) {
            (*cf).error = E2BIG;
        } else {
            msg = xmalloc(msglen) as *mut msg_write_open;
            (*msg).stream = (*cf).stream;
            (*msg).fd = fd;
            (*msg).flags = flags;
            memcpy(
                msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
                (*cf).path as *const ::core::ffi::c_void,
                msglen.wrapping_sub(::core::mem::size_of::<msg_write_open>()),
            );
            if proc_send(
                (*cf).peer,
                msgtype::MSG_WRITE_OPEN,
                -1 as ::core::ffi::c_int,
                msg as *const ::core::ffi::c_void,
                msglen,
            ) != 0 as ::core::ffi::c_int
            {
                free(msg as *mut ::core::ffi::c_void);
                (*cf).error = EINVAL;
            } else {
                free(msg as *mut ::core::ffi::c_void);
                return;
            }
        }
    }
    file_fire_done(cf);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_read(
    mut c: *mut client,
    mut path: *const ::core::ffi::c_char,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) -> *mut client_file {
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut msg: *mut msg_read_open = ::core::ptr::null_mut::<msg_read_open>();
    let mut msglen: size_t = 0;
    let mut fd: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
    let c2rust_fresh1 = file_next_stream;
    file_next_stream += 1;
    let mut stream: u_int = c2rust_fresh1 as u_int;
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut size: size_t = 0;
    let mut buffer: [::core::ffi::c_char; 8192] = [0; 8192];
    '_done: {
        if strcmp(path, b"-\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
            cf = file_create_with_client(c, stream as ::core::ffi::c_int, cb, cbdata);
            (*cf).path = xstrdup(b"-\0".as_ptr() as *const ::core::ffi::c_char);
            fd = STDIN_FILENO;
            if c.is_null()
                || (*c).flags & CLIENT_ATTACHED as uint64_t != 0
                || (*c).flags & CLIENT_CONTROL as uint64_t != 0
            {
                (*cf).error = EBADF;
                break '_done;
            }
        } else {
            cf = file_create_with_client(c, stream as ::core::ffi::c_int, cb, cbdata);
            (*cf).path = file_get_path(c, path);
            if c.is_null() || (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
                f = fopen((*cf).path, b"rb\0".as_ptr() as *const ::core::ffi::c_char);
                if f.is_null() {
                    (*cf).error = *__errno_location();
                    break '_done;
                } else {
                    loop {
                        size = fread(
                            &raw mut buffer as *mut ::core::ffi::c_char as *mut ::core::ffi::c_void,
                            1 as size_t,
                            ::core::mem::size_of::<[::core::ffi::c_char; 8192]>(),
                            f,
                        ) as size_t;
                        if ferror(f) != 0 {
                            (*cf).error = *__errno_location();
                            break '_done;
                        } else if evbuffer_add(
                            (*cf).buffer,
                            &raw mut buffer as *mut ::core::ffi::c_char
                                as *const ::core::ffi::c_void,
                            size,
                        ) != 0 as ::core::ffi::c_int
                        {
                            (*cf).error = ENOMEM;
                            break '_done;
                        } else if size != ::core::mem::size_of::<[::core::ffi::c_char; 8192]>() {
                            break;
                        }
                    }
                    if ferror(f) != 0 {
                        (*cf).error = EIO;
                        break '_done;
                    } else {
                        break '_done;
                    }
                }
            }
        }
        msglen = strlen((*cf).path)
            .wrapping_add(1 as size_t)
            .wrapping_add(::core::mem::size_of::<msg_read_open>());
        if msglen > (MAX_IMSGSIZE as usize).wrapping_sub(IMSG_HEADER_SIZE) {
            (*cf).error = E2BIG;
        } else {
            msg = xmalloc(msglen) as *mut msg_read_open;
            (*msg).stream = (*cf).stream;
            (*msg).fd = fd;
            memcpy(
                msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
                (*cf).path as *const ::core::ffi::c_void,
                msglen.wrapping_sub(::core::mem::size_of::<msg_read_open>()),
            );
            if proc_send(
                (*cf).peer,
                msgtype::MSG_READ_OPEN,
                -1 as ::core::ffi::c_int,
                msg as *const ::core::ffi::c_void,
                msglen,
            ) != 0 as ::core::ffi::c_int
            {
                free(msg as *mut ::core::ffi::c_void);
                (*cf).error = EINVAL;
            } else {
                free(msg as *mut ::core::ffi::c_void);
                return cf;
            }
        }
    }
    if !f.is_null() {
        fclose(f);
    }
    file_fire_done(cf);
    return ::core::ptr::null_mut::<client_file>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_cancel(mut cf: *mut client_file) {
    let mut msg: msg_read_cancel = msg_read_cancel { stream: 0 };
    log_debug(
        b"read cancel file %d\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
    );
    if (*cf).closed != 0 {
        return;
    }
    (*cf).closed = 1 as ::core::ffi::c_int;
    msg.stream = (*cf).stream;
    proc_send(
        (*cf).peer,
        msgtype::MSG_READ_CANCEL,
        -1 as ::core::ffi::c_int,
        &raw mut msg as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_read_cancel>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_push(mut cf: *mut client_file) {
    let mut msg: *mut msg_write_data = ::core::ptr::null_mut::<msg_write_data>();
    let mut msglen: size_t = 0;
    let mut sent: size_t = 0;
    let mut left: size_t = 0;
    let mut close_0: msg_write_close = msg_write_close { stream: 0 };
    msg = xmalloc(::core::mem::size_of::<msg_write_data>()) as *mut msg_write_data;
    left = evbuffer_get_length((*cf).buffer as *const evbuffer);
    while left != 0 as size_t {
        sent = left;
        if sent
            > (MAX_IMSGSIZE as usize)
                .wrapping_sub(IMSG_HEADER_SIZE)
                .wrapping_sub(::core::mem::size_of::<msg_write_data>())
        {
            sent = (MAX_IMSGSIZE as usize)
                .wrapping_sub(IMSG_HEADER_SIZE)
                .wrapping_sub(::core::mem::size_of::<msg_write_data>())
                as size_t;
        }
        msglen = ::core::mem::size_of::<msg_write_data>().wrapping_add(sent) as size_t;
        msg = xrealloc(msg as *mut ::core::ffi::c_void, msglen) as *mut msg_write_data;
        (*msg).stream = (*cf).stream;
        memcpy(
            msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void,
            evbuffer_pullup((*cf).buffer, -1 as ssize_t) as *const ::core::ffi::c_void,
            sent,
        );
        if proc_send(
            (*cf).peer,
            msgtype::MSG_WRITE,
            -1 as ::core::ffi::c_int,
            msg as *const ::core::ffi::c_void,
            msglen,
        ) != 0 as ::core::ffi::c_int
        {
            break;
        }
        evbuffer_drain((*cf).buffer, sent);
        left = evbuffer_get_length((*cf).buffer as *const evbuffer);
        log_debug(
            b"file %d sent %zu, left %zu\0".as_ptr() as *const ::core::ffi::c_char,
            (*cf).stream,
            sent,
            left,
        );
    }
    if left != 0 as size_t {
        (*cf).push_pending = true;
    } else if (*cf).stream > 2 as ::core::ffi::c_int {
        close_0.stream = (*cf).stream;
        proc_send(
            (*cf).peer,
            msgtype::MSG_WRITE_CLOSE,
            -1 as ::core::ffi::c_int,
            &raw mut close_0 as *const ::core::ffi::c_void,
            ::core::mem::size_of::<msg_write_close>(),
        );
        if (*cf).c.is_null()
            || !(*(*cf).c).flags as ::core::ffi::c_ulonglong & CLIENT_WRITE_ACK != 0
        {
            file_fire_done(cf);
        }
    }
    free(msg as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write_left(mut files: *mut client_files) -> ::core::ffi::c_int {
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut waiting: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    cf = client_files_RB_MINMAX(files, RB_NEGINF);
    while !cf.is_null() {
        if matches!(
            &*(*cf).native,
            Some(ClientFileIo::PollableWrite { unwritten, .. }) if *unwritten != 0
        ) {
            waiting += 1;
        }
        cf = client_files_RB_NEXT(cf);
    }
    return (waiting != 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
}
unsafe fn file_close_resource(io: &mut IoContext<'_>, cf: *mut client_file) {
    let Some(native) = (*(*cf).native).take() else {
        return;
    };
    let resource = match native {
        ClientFileIo::ImmediateRead { resource }
        | ClientFileIo::ImmediateWrite { resource, .. }
        | ClientFileIo::PollableRead { resource, .. }
        | ClientFileIo::PollableWrite { resource, .. } => resource,
    };
    if matches!(
        io.resources().lifecycle(resource),
        Ok(crate::runtime::io::ResourceLifecycle::Active)
    ) {
        let _ = io
            .resources_mut()
            .begin_quiesce(resource, QuiesceIntent::Close);
    }
    let _ = io.resources_mut().finish_quiesce(resource);
}

unsafe fn file_write_finished(io: &mut IoContext<'_>, cf: *mut client_file) {
    let mut msg: msg_write_done = msg_write_done {
        stream: 0,
        error: 0,
    };
    file_close_resource(io, cf);
    msg.stream = (*cf).stream;
    msg.error = (*cf).error;
    proc_send(
        (*cf).peer,
        msgtype::MSG_WRITE_DONE,
        -1 as ::core::ffi::c_int,
        &raw mut msg as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_write_done>(),
    );
    if (*cf).cb.is_some() {
        (*cf).cb.expect("non-null function pointer")(
            ::core::ptr::null_mut::<client>(),
            ::core::ptr::null::<::core::ffi::c_char>(),
            0 as ::core::ffi::c_int,
            -1 as ::core::ffi::c_int,
            ::core::ptr::null_mut::<evbuffer>(),
            (*cf).data,
        );
    }
    file_free(cf);
}

unsafe fn file_immediate_write_turn(io: &mut IoContext<'_>, cf: *mut client_file) -> bool {
    let Some(ClientFileIo::ImmediateWrite {
        resource,
        pending,
        close_requested,
    }) = (*(*cf).native).as_mut()
    else {
        return false;
    };
    let Some((bytes, cursor)) = pending.front_mut() else {
        return *close_requested;
    };
    let Ok(descriptor) = io.resources().descriptor(*resource) else {
        (*cf).error = EIO;
        pending.clear();
        return *close_requested;
    };
    match fd_write(descriptor, &bytes[*cursor..]) {
        Ok(0) => {
            (*cf).error = EIO;
            pending.clear();
        }
        Ok(written) => {
            *cursor += written;
            if *cursor == bytes.len() {
                pending.pop_front();
            }
        }
        Err(error) => {
            (*cf).error = error as i32;
            pending.clear();
        }
    }
    *close_requested && pending.is_empty()
}

unsafe fn file_immediate_read_turn(io: &mut IoContext<'_>, cf: *mut client_file) -> bool {
    let Some(ClientFileIo::ImmediateRead { resource }) = (*(*cf).native).as_ref() else {
        return false;
    };
    let Ok(descriptor) = io.resources().descriptor(*resource) else {
        (*cf).error = EIO;
        return true;
    };
    let mut bytes = vec![0; 16 * 1024];
    match fd_read(descriptor, &mut bytes) {
        Ok(0) => true,
        Ok(length) => {
            file_send_read(cf, &bytes[..length]);
            false
        }
        Err(error) => {
            (*cf).error = error as i32;
            true
        }
    }
}

unsafe fn file_read_finished(io: &mut IoContext<'_>, cf: *mut client_file) {
    let mut done = msg_read_done {
        stream: (*cf).stream,
        error: (*cf).error,
    };
    proc_send(
        (*cf).peer,
        msgtype::MSG_READ_DONE,
        -1,
        (&raw mut done).cast(),
        ::core::mem::size_of::<msg_read_done>(),
    );
    file_close_resource(io, cf);
    file_free(cf);
}

unsafe fn file_install_io(
    io: &mut IoContext<'_>,
    cf: *mut client_file,
    descriptor: OwnedFd,
    read_mode: bool,
) -> Result<(), ::core::ffi::c_int> {
    let class = classify(descriptor.as_fd().as_raw_fd())
        .map_err(|error| error.raw_os_error().unwrap_or(EIO))?;
    let resource = io
        .resources_mut()
        .try_register(
            UnregisteredResource::Fd(descriptor),
            ModelLink::File((*cf).stream),
        )
        .map_err(|error| {
            drop(error.into_resource());
            EIO
        })?;
    if matches!(class, FdClass::Immediate(_)) {
        *(*cf).native = Some(if read_mode {
            ClientFileIo::ImmediateRead { resource }
        } else {
            ClientFileIo::ImmediateWrite {
                resource,
                pending: VecDeque::new(),
                close_requested: false,
            }
        });
        return Ok(());
    }

    let source = io.resources().source(resource).map_err(|_| EIO)?;
    let lease = io
        .resources()
        .try_lease_pollable(resource)
        .map_err(|_| EIO)?;
    let (cancel, cancel_receiver) = watch::channel(false);
    let (mode, output) = if read_mode {
        (FileTaskMode::Read, None)
    } else {
        let (sender, receiver) = file_output_channel();
        (FileTaskMode::Write(receiver), Some(sender))
    };
    let task = FileTransport::new(
        source,
        lease,
        mode,
        io.file_events(),
        cancel_receiver,
        ResourceFlowProducer::new(source, io.data_entry()),
    );
    io.try_spawn_io_task(TaskMetadata::new(source, IoTaskKind::Pollable), task.run())
        .map_err(|_| EIO)?;
    *(*cf).native = Some(if read_mode {
        ClientFileIo::PollableRead {
            resource,
            source,
            cancel,
        }
    } else {
        ClientFileIo::PollableWrite {
            resource,
            source,
            output,
            cancel,
            backlog: VecDeque::new(),
            close_requested: false,
            unwritten: 0,
        }
    });
    Ok(())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write_open(
    io: &mut IoContext<'_>,
    mut files: *mut client_files,
    mut peer: *mut tmuxpeer,
    mut imsg: *mut imsg,
    mut allow_streams: ::core::ffi::c_int,
    mut close_received: ::core::ffi::c_int,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) {
    let mut msg: *mut msg_write_open = (*imsg).data as *mut msg_write_open;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut path: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut reply: msg_write_ready = msg_write_ready {
        stream: 0,
        error: 0,
    };
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let flags: ::core::ffi::c_int = O_NONBLOCK | O_WRONLY | O_CREAT;
    let mut error: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut fd = -1;
    if msglen < ::core::mem::size_of::<msg_write_open>() {
        fatalx(b"bad MSG_WRITE_OPEN size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if msglen == ::core::mem::size_of::<msg_write_open>() {
        path = b"-\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        path = msg.offset(1 as ::core::ffi::c_int as isize) as *const ::core::ffi::c_char;
    }
    log_debug(
        b"open write file %d %s\0".as_ptr() as *const ::core::ffi::c_char,
        (*msg).stream,
        path,
    );
    find.stream = (*msg).stream;
    if !client_files_RB_FIND(files, &raw mut find).is_null() {
        error = EBADF;
    } else {
        cf = file_create_with_peer(peer, files, (*msg).stream, cb, cbdata);
        if (*cf).closed != 0 {
            error = EBADF;
        } else {
            if (*msg).fd == -1 as ::core::ffi::c_int {
                fd = open(path, (*msg).flags | flags, 0o644 as ::core::ffi::c_int);
            } else if allow_streams != 0 {
                if (*msg).fd != STDOUT_FILENO && (*msg).fd != STDERR_FILENO {
                    *__errno_location() = EBADF;
                } else {
                    fd = dup((*msg).fd);
                    if close_received != 0 {
                        close((*msg).fd);
                    }
                }
            } else {
                *__errno_location() = EBADF;
            }
            if fd == -1 as ::core::ffi::c_int {
                error = *__errno_location();
            } else if let Err(io_error) = file_install_io(io, cf, OwnedFd::from_raw_fd(fd), false) {
                error = io_error;
            }
        }
    }
    reply.stream = (*msg).stream;
    reply.error = error;
    proc_send(
        peer,
        msgtype::MSG_WRITE_READY,
        -1 as ::core::ffi::c_int,
        &raw mut reply as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_write_ready>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe fn file_write_data(
    io: &mut IoContext<'_>,
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) {
    let mut msg: *mut msg_write_data = (*imsg).data as *mut msg_write_data;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut size: size_t = msglen.wrapping_sub(::core::mem::size_of::<msg_write_data>());
    if msglen < ::core::mem::size_of::<msg_write_data>() {
        fatalx(b"bad MSG_WRITE size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        fatalx(b"unknown stream number\0".as_ptr() as *const ::core::ffi::c_char);
    }
    log_debug(
        b"write %zu to file %d\0".as_ptr() as *const ::core::ffi::c_char,
        size,
        (*cf).stream,
    );
    let bytes = ::core::slice::from_raw_parts(msg.offset(1).cast::<u8>(), size);
    match (*(*cf).native).as_mut() {
        Some(ClientFileIo::ImmediateWrite { pending, .. }) => {
            pending.push_back((bytes.to_vec(), 0));
            let _ = file_immediate_write_turn(io, cf);
        }
        Some(ClientFileIo::PollableWrite {
            output: Some(_),
            backlog,
            unwritten,
            ..
        }) => {
            backlog.push_back(bytes.to_vec());
            *unwritten += bytes.len();
            file_pollable_write_flush(cf);
        }
        _ => {}
    }
}
#[unsafe(no_mangle)]
pub unsafe fn file_write_close(
    io: &mut IoContext<'_>,
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) {
    let mut msg: *mut msg_write_close = (*imsg).data as *mut msg_write_close;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    if msglen != ::core::mem::size_of::<msg_write_close>() {
        fatalx(b"bad MSG_WRITE_CLOSE size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        fatalx(b"unknown stream number\0".as_ptr() as *const ::core::ffi::c_char);
    }
    log_debug(
        b"close file %d\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
    );
    (*cf).closed = 1 as ::core::ffi::c_int;
    match (*(*cf).native).as_mut() {
        Some(ClientFileIo::ImmediateWrite {
            close_requested, ..
        }) => {
            *close_requested = true;
            if file_immediate_write_turn(io, cf) {
                file_write_finished(io, cf);
            }
        }
        Some(ClientFileIo::ImmediateRead { .. }) | None => file_write_finished(io, cf),
        Some(ClientFileIo::PollableWrite {
            close_requested, ..
        }) => {
            *close_requested = true;
            file_pollable_write_flush(cf);
        }
        Some(ClientFileIo::PollableRead { .. }) => {}
    }
}
unsafe fn file_send_read(cf: *mut client_file, bytes: &[u8]) {
    // Each MSG_READ frame must fit in one imsg (upstream file_read_callback);
    // a larger payload is rejected by the peer transport and drops the peer.
    let chunk_limit = (MAX_IMSGSIZE as usize)
        .wrapping_sub(IMSG_HEADER_SIZE)
        .wrapping_sub(::core::mem::size_of::<msg_read_data>());
    for chunk in bytes.chunks(chunk_limit) {
        log_debug(
            b"read %zu from file %d\0".as_ptr() as *const ::core::ffi::c_char,
            chunk.len(),
            (*cf).stream,
        );
        let message_size = ::core::mem::size_of::<msg_read_data>() + chunk.len();
        let mut message = vec![0u8; message_size];
        let header = message.as_mut_ptr().cast::<msg_read_data>();
        (*header).stream = (*cf).stream;
        message[::core::mem::size_of::<msg_read_data>()..].copy_from_slice(chunk);
        proc_send(
            (*cf).peer,
            msgtype::MSG_READ,
            -1,
            message.as_ptr().cast(),
            message.len(),
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_read_open(
    io: &mut IoContext<'_>,
    mut files: *mut client_files,
    mut peer: *mut tmuxpeer,
    mut imsg: *mut imsg,
    mut allow_streams: ::core::ffi::c_int,
    mut close_received: ::core::ffi::c_int,
    mut cb: client_file_cb,
    mut cbdata: *mut ::core::ffi::c_void,
) {
    let mut msg: *mut msg_read_open = (*imsg).data as *mut msg_read_open;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut path: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut reply: msg_read_done = msg_read_done {
        stream: 0,
        error: 0,
    };
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let flags: ::core::ffi::c_int = O_NONBLOCK | O_RDONLY;
    let mut error: ::core::ffi::c_int = 0;
    let mut fd = -1;
    if msglen < ::core::mem::size_of::<msg_read_open>() {
        fatalx(b"bad MSG_READ_OPEN size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if msglen == ::core::mem::size_of::<msg_read_open>() {
        path = b"-\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        path = msg.offset(1 as ::core::ffi::c_int as isize) as *const ::core::ffi::c_char;
    }
    log_debug(
        b"open read file %d %s\0".as_ptr() as *const ::core::ffi::c_char,
        (*msg).stream,
        path,
    );
    find.stream = (*msg).stream;
    if !client_files_RB_FIND(files, &raw mut find).is_null() {
        error = EBADF;
    } else {
        cf = file_create_with_peer(peer, files, (*msg).stream, cb, cbdata);
        if (*cf).closed != 0 {
            error = EBADF;
        } else {
            if (*msg).fd == -1 as ::core::ffi::c_int {
                fd = open(path, flags);
            } else if allow_streams != 0 {
                if (*msg).fd != STDIN_FILENO {
                    *__errno_location() = EBADF;
                } else {
                    fd = dup((*msg).fd);
                    if close_received != 0 {
                        close((*msg).fd);
                    }
                }
            } else {
                *__errno_location() = EBADF;
            }
            if fd == -1 as ::core::ffi::c_int {
                error = *__errno_location();
            } else if let Err(io_error) = file_install_io(io, cf, OwnedFd::from_raw_fd(fd), true) {
                error = io_error;
            } else if matches!(*(*cf).native, Some(ClientFileIo::ImmediateRead { .. })) {
                if !file_immediate_read_turn(io, cf) {
                    return;
                }
                error = (*cf).error;
                file_close_resource(io, cf);
            } else {
                return;
            }
        }
    }
    reply.stream = (*msg).stream;
    reply.error = error;
    proc_send(
        peer,
        msgtype::MSG_READ_DONE,
        -1 as ::core::ffi::c_int,
        &raw mut reply as *const ::core::ffi::c_void,
        ::core::mem::size_of::<msg_read_done>(),
    );
    if !cf.is_null() && (*(*cf).native).is_none() {
        file_free(cf);
    }
}
#[unsafe(no_mangle)]
pub unsafe fn file_read_cancel(
    io: &mut IoContext<'_>,
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) {
    let mut msg: *mut msg_read_cancel = (*imsg).data as *mut msg_read_cancel;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    if msglen != ::core::mem::size_of::<msg_read_cancel>() {
        fatalx(b"bad MSG_READ_CANCEL size\0".as_ptr() as *const ::core::ffi::c_char);
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        fatalx(b"unknown stream number\0".as_ptr() as *const ::core::ffi::c_char);
    }
    log_debug(
        b"cancel file %d\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
    );
    if let Some(ClientFileIo::PollableRead { cancel, .. }) = (*(*cf).native).as_ref() {
        let _ = cancel.send(true);
    } else {
        file_close_resource(io, cf);
        let mut done = msg_read_done {
            stream: (*cf).stream,
            error: 0,
        };
        proc_send(
            (*cf).peer,
            msgtype::MSG_READ_DONE,
            -1,
            (&raw mut done).cast(),
            ::core::mem::size_of::<msg_read_done>(),
        );
        file_free(cf);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write_ready(
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut msg: *mut msg_write_ready = (*imsg).data as *mut msg_write_ready;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    if msglen != ::core::mem::size_of::<msg_write_ready>() {
        return -1 as ::core::ffi::c_int;
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if (*msg).error != 0 as ::core::ffi::c_int {
        (*cf).error = (*msg).error;
        file_fire_done(cf);
    } else {
        file_push(cf);
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_write_done(
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut msg: *mut msg_write_done = (*imsg).data as *mut msg_write_done;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    if msglen != ::core::mem::size_of::<msg_write_done>() {
        return -1 as ::core::ffi::c_int;
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if (*cf).c.is_null() || !(*(*cf).c).flags as ::core::ffi::c_ulonglong & CLIENT_WRITE_ACK != 0 {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"file %d write done\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
    );
    (*cf).error = (*msg).error;
    file_fire_done(cf);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_read_data(
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut msg: *mut msg_read_data = (*imsg).data as *mut msg_read_data;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    let mut bdata: *mut ::core::ffi::c_void =
        msg.offset(1 as ::core::ffi::c_int as isize) as *mut ::core::ffi::c_void;
    let mut bsize: size_t = msglen.wrapping_sub(::core::mem::size_of::<msg_read_data>());
    if msglen < ::core::mem::size_of::<msg_read_data>() {
        return -1 as ::core::ffi::c_int;
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"file %d read %zu bytes\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
        bsize,
    );
    if (*cf).error == 0 as ::core::ffi::c_int && (*cf).closed == 0 {
        if evbuffer_add((*cf).buffer, bdata, bsize) != 0 as ::core::ffi::c_int {
            (*cf).error = ENOMEM;
            file_fire_done(cf);
        } else {
            file_fire_read(cf);
        }
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn file_read_done(
    mut files: *mut client_files,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut msg: *mut msg_read_done = (*imsg).data as *mut msg_read_done;
    let mut msglen: size_t = ((*imsg).hdr.len as size_t).wrapping_sub(IMSG_HEADER_SIZE);
    let mut find: client_file = client_file::lookup(0);
    let mut cf: *mut client_file = ::core::ptr::null_mut::<client_file>();
    if msglen != ::core::mem::size_of::<msg_read_done>() {
        return -1 as ::core::ffi::c_int;
    }
    find.stream = (*msg).stream;
    cf = client_files_RB_FIND(files, &raw mut find);
    if cf.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"file %d read done\0".as_ptr() as *const ::core::ffi::c_char,
        (*cf).stream,
    );
    (*cf).error = (*msg).error;
    file_fire_done(cf);
    return 0 as ::core::ffi::c_int;
}

pub(crate) unsafe fn file_dispatch(driver: &mut crate::app::driver::RoleDriver) {
    file_fire_pending_done();
    driver.dispatch_file_turn(|_io, event| unsafe {
        let source = match &event {
            FileDriverEvent::Data { source, .. }
            | FileDriverEvent::WriteProgress { source, .. }
            | FileDriverEvent::Done { source, .. } => *source,
        };
        let cf = file_find_source(source);
        if cf.is_null() {
            return;
        }
        match event {
            FileDriverEvent::Data { bytes, .. } => file_send_read(cf, &bytes),
            FileDriverEvent::WriteProgress { bytes, .. } => {
                if let Some(ClientFileIo::PollableWrite { unwritten, .. }) =
                    (*(*cf).native).as_mut()
                {
                    *unwritten = unwritten.saturating_sub(bytes);
                }
                file_pollable_write_flush(cf);
                if let Some(callback) = (*cf).cb {
                    callback(
                        ::core::ptr::null_mut(),
                        ::core::ptr::null(),
                        0,
                        -1,
                        ::core::ptr::null_mut(),
                        (*cf).data,
                    );
                }
            }
            FileDriverEvent::Done { error, .. } => {
                (*cf).error = error.unwrap_or(0);
                (*cf).done_pending = true;
            }
        }
    });

    let files = (*(&raw mut CLIENT_FILE_TREES))
        .values()
        .flat_map(|tree| tree.values().copied())
        .collect::<Vec<_>>();
    for cf in files {
        if matches!(*(*cf).native, Some(ClientFileIo::ImmediateRead { .. }))
            && file_immediate_read_turn(&mut driver.io_context(), cf)
        {
            file_read_finished(&mut driver.io_context(), cf);
            continue;
        }
        if matches!(*(*cf).native, Some(ClientFileIo::ImmediateWrite { .. }))
            && file_immediate_write_turn(&mut driver.io_context(), cf)
        {
            file_write_finished(&mut driver.io_context(), cf);
            continue;
        }
        if (*cf).push_pending {
            (*cf).push_pending = false;
            if (*cf).c.is_null() || !(*(*cf).c).flags & CLIENT_DEAD as uint64_t != 0 {
                file_push(cf);
            }
        }
        if !(*cf).done_pending {
            continue;
        }
        let source = match (*(*cf).native).as_ref() {
            Some(ClientFileIo::PollableRead { source, .. })
            | Some(ClientFileIo::PollableWrite { source, .. }) => Some(*source),
            _ => None,
        };
        if source.is_some_and(|source| driver.io_context().resources().has_task(source)) {
            continue;
        }
        (*cf).done_pending = false;
        let write_mode = matches!(*(*cf).native, Some(ClientFileIo::PollableWrite { .. }));
        if write_mode {
            file_write_finished(&mut driver.io_context(), cf);
        } else {
            let mut done = msg_read_done {
                stream: (*cf).stream,
                error: (*cf).error,
            };
            proc_send(
                (*cf).peer,
                msgtype::MSG_READ_DONE,
                -1,
                (&raw mut done).cast(),
                ::core::mem::size_of::<msg_read_done>(),
            );
            file_close_resource(&mut driver.io_context(), cf);
            file_free(cf);
        }
    }
}

unsafe fn file_find_source(source: ResourceEpoch) -> *mut client_file {
    for tree in (*(&raw mut CLIENT_FILE_TREES)).values() {
        for cf in tree.values().copied() {
            let matches = match (*(*cf).native).as_ref() {
                Some(ClientFileIo::PollableRead {
                    source: candidate, ..
                })
                | Some(ClientFileIo::PollableWrite {
                    source: candidate, ..
                }) => *candidate == source,
                _ => false,
            };
            if matches {
                return cf;
            }
        }
    }
    ::core::ptr::null_mut()
}
