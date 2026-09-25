pub use crate::app::server_client::client;
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use tokio::time::{Duration, Instant};

use crate::app::core::CoreHandle;
use crate::command::cmd_find::cmd_find_from_pane;
pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal};
use crate::platform::libc_bindings::{
    __errno_location, ENOMEM, bsearch, free, memcpy, memset, strchr, strcmp, strlen, strncmp,
    strpbrk, strsep, strstr, strtol, strtonum, time,
};
use crate::platform::opaque::OpaqueCString;
use crate::runtime::buffer::Buffer;
use crate::runtime::deadline::{
    DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DeadlineRevision, DueDeadline,
    InputDeadlineOwner,
};
pub use crate::terminal::screen_write::screen_write_ctx;
use crate::terminal::screen_write::{
    screen_write_alignmenttest, screen_write_alternateoff, screen_write_alternateon,
    screen_write_backspace, screen_write_carriagereturn, screen_write_clearcharacter,
    screen_write_clearendofline, screen_write_clearendofscreen, screen_write_clearhistory,
    screen_write_clearline, screen_write_clearscreen, screen_write_clearstartofline,
    screen_write_clearstartofscreen, screen_write_collect_add, screen_write_collect_end,
    screen_write_cursordown, screen_write_cursorleft, screen_write_cursormove,
    screen_write_cursorright, screen_write_cursorup, screen_write_deletecharacter,
    screen_write_deleteline, screen_write_end_sync, screen_write_fullredraw,
    screen_write_insertcharacter, screen_write_insertline, screen_write_linefeed,
    screen_write_mode_clear, screen_write_mode_set, screen_write_rawstring, screen_write_reset,
    screen_write_reverseindex, screen_write_scrolldown, screen_write_scrollregion,
    screen_write_scrollup, screen_write_setselection, screen_write_start,
    screen_write_start_callback, screen_write_start_pane, screen_write_start_sync,
    screen_write_stop, screen_write_stop_sync,
};
pub use crate::terminal::tty::tty_code_code;
pub use crate::terminal::tty::tty_ctx;
use crate::terminal::tty::{tty_default_colours, tty_putcode_ss, tty_puts, tty_set_selection};

pub use crate::app::paste::paste_buffer;
use crate::app::paste::{paste_add, paste_buffer_data, paste_get_top};
pub use crate::app::server_client::client_theme;
pub use crate::app::server_client::input_requests;
pub use crate::config::options::options;
use crate::mux::alerts::alerts_queue;
pub use crate::mux::session::session;
use crate::mux::session::session_has;
pub use crate::mux::window::{colour_palette, window, window_pane, winlink};
use crate::mux::window::{
    window_pane_get_bg, window_pane_get_fg, window_pane_get_fg_control_client,
    window_pane_get_new_data, window_pane_get_theme, window_pane_update_used_data, window_set_name,
    window_update_activity,
};
pub use crate::terminal::grid::{grid, grid_cell, grid_line, osc133_data, utf8_data};
pub use crate::terminal::hyperlinks::hyperlinks;
use crate::terminal::screen::screen_set_progress_bar;
pub use crate::terminal::screen::{progress_bar_state, screen, screen_cursor_style};
use crate::terminal::utf8::utf8_state;

pub use crate::config::options::options_entry;

pub use crate::terminal::screen_write::screen_write_citem;

use crate::app::server::clients as server_clients;
use crate::app::server_fn::{server_redraw_window_borders, server_status_window};
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_int, event_payload_set_pane, event_payload_set_session,
    event_payload_set_string, event_payload_set_target, event_payload_set_time,
    event_payload_set_uint, event_payload_set_window,
};
use crate::events::{events_fire, events_fire_pane};

unsafe extern "C" {
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xrealloc(_: *mut ::core::ffi::c_void, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xstrndup(_: *const ::core::ffi::c_char, _: size_t) -> *mut ::core::ffi::c_char;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    static mut global_w_options: *mut options;
    unsafe fn get_timer() -> uint64_t;
    unsafe fn getversion() -> *const ::core::ffi::c_char;
    unsafe fn options_get_only(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *mut options_entry;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn options_set_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_longlong,
    ) -> *mut options_entry;
    unsafe fn options_remove_or_default(
        _: *mut options_entry,
        _: *const ::core::ffi::c_char,
        _: *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn colour_join_rgb(_: u_char, _: u_char, _: u_char) -> ::core::ffi::c_int;
    unsafe fn colour_split_rgb(
        _: ::core::ffi::c_int,
        _: *mut u_char,
        _: *mut u_char,
        _: *mut u_char,
    );
    unsafe fn colour_force_rgb(_: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn colour_parseX11(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn colour_palette_clear(_: *mut colour_palette);
    unsafe fn colour_palette_get(
        _: *mut colour_palette,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn colour_palette_set(
        _: *mut colour_palette,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    static grid_default_cell: grid_cell;
    unsafe fn grid_set_tab(_: *mut grid_cell, _: u_int);
    unsafe fn grid_cells_look_equal(_: *const grid_cell, _: *const grid_cell)
    -> ::core::ffi::c_int;
    unsafe fn grid_get_cell(_: *mut grid, _: u_int, _: u_int, _: *mut grid_cell);
    unsafe fn grid_get_line(_: *mut grid, _: u_int) -> *mut grid_line;
    unsafe fn screen_set_cursor_style(
        _: u_int,
        _: *mut screen_cursor_style,
        _: *mut ::core::ffi::c_int,
    );
    unsafe fn screen_set_cursor_colour(_: *mut screen, _: ::core::ffi::c_int);
    unsafe fn screen_set_title(
        _: *mut screen,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn screen_set_path(
        _: *mut screen,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn screen_push_title(_: *mut screen);
    unsafe fn screen_pop_title(_: *mut screen);
    unsafe fn utf8_set(_: *mut utf8_data, _: u_char);
    unsafe fn utf8_copy(_: *mut utf8_data, _: *const utf8_data);
    unsafe fn utf8_open(_: *mut utf8_data, _: u_char) -> utf8_state;
    unsafe fn utf8_append(_: *mut utf8_data, _: u_char) -> utf8_state;
    unsafe fn utf8_isvalid(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn hyperlinks_put(
        _: *mut hyperlinks,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
    ) -> u_int;
}
pub use crate::platform::libc_bindings::bitstr_t;
pub use crate::platform::libc_bindings::{size_t, time_t, u_char, u_int, u_short, uint64_t};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_ctx {
    pub wp: *mut window_pane,
    pub ctx: screen_write_ctx,
    pub palette: *mut colour_palette,
    pub c: *mut client,
    pub cell: input_cell,
    pub old_cell: input_cell,
    pub old_cx: u_int,
    pub old_cy: u_int,
    pub old_mode: ::core::ffi::c_int,
    pub interm_buf: [u_char; 4],
    pub interm_len: size_t,
    pub param_buf: [u_char; 64],
    pub param_len: size_t,
    pub input_buf: *mut u_char,
    pub input_len: size_t,
    pub input_space: size_t,
    pub input_end: input_end_type,
    pub param_list: [input_param; 24],
    pub param_list_len: u_int,
    pub utf8data: utf8_data,
    pub utf8started: ::core::ffi::c_int,
    pub ch: ::core::ffi::c_int,
    pub last: utf8_data,
    pub state: *const input_state,
    pub flags: ::core::ffi::c_int,
    pub requests: input_requests,
    pub request_count: u_int,
}
#[repr(C)]
pub struct input_request {
    pub c: *mut client,
    pub ictx: *mut input_ctx,
    pub r#type: input_request_type,
    pub t: uint64_t,
    pub end: input_end_type,
    pub idx: ::core::ffi::c_int,
    /// The complete reply an `INPUT_REQUEST_QUEUE` request holds back until the
    /// requests queued before it have been answered.
    ///
    /// Only that type owns a reply. A palette or clipboard request is answered
    /// from `input_request_reply`, whose data belongs to its caller, so it
    /// leaves this empty and nothing here can release the wrong payload.
    ///
    /// The owner is declared through [`OpaqueCString`] because this struct is
    /// still reached from generated `extern` declarations; it holds exactly the
    /// bytes `xvasprintf` used to produce.
    pub reply: Option<OpaqueCString>,
    pub entry: C2Rust_Unnamed_31,
    pub centry: C2Rust_Unnamed_30,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_30 {
    pub tqe_next: *mut input_request,
    pub tqe_prev: *mut *mut input_request,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_31 {
    pub tqe_next: *mut input_request,
    pub tqe_prev: *mut *mut input_request,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct input_end_type(pub ::core::ffi::c_uint);
impl input_end_type {
    pub const INPUT_END_ST: Self = Self(0);
    pub const INPUT_END_BEL: Self = Self(1);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct input_request_type(pub ::core::ffi::c_uint);
impl input_request_type {
    pub const INPUT_REQUEST_PALETTE: Self = Self(0);
    pub const INPUT_REQUEST_CLIPBOARD: Self = Self(1);
    pub const INPUT_REQUEST_QUEUE: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_state {
    pub name: *const ::core::ffi::c_char,
    pub enter: Option<unsafe extern "C" fn(*mut input_ctx) -> ()>,
    pub exit: Option<unsafe extern "C" fn(*mut input_ctx) -> ()>,
    pub transitions: *const input_transition,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_transition {
    pub first: ::core::ffi::c_int,
    pub last: ::core::ffi::c_int,
    pub handler: Option<unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int>,
    pub state: *const input_state,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_param {
    pub r#type: C2Rust_Unnamed_33,
    pub c2rust_unnamed: C2Rust_Unnamed_32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub union C2Rust_Unnamed_32 {
    pub num: ::core::ffi::c_int,
    pub str: *mut ::core::ffi::c_char,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct C2Rust_Unnamed_33(pub ::core::ffi::c_uint);
impl C2Rust_Unnamed_33 {
    pub const INPUT_MISSING: Self = Self(0);
    pub const INPUT_NUMBER: Self = Self(1);
    pub const INPUT_STRING: Self = Self(2);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_cell {
    pub cell: grid_cell,
    pub set: ::core::ffi::c_int,
    pub g0set: ::core::ffi::c_int,
    pub g1set: ::core::ffi::c_int,
}
pub type screen_write_init_ctx_cb =
    Option<unsafe extern "C" fn(*mut screen_write_ctx, *mut tty_ctx) -> ()>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_request_palette_data {
    pub idx: ::core::ffi::c_int,
    pub c: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_request_clipboard_data {
    pub buf: *mut ::core::ffi::c_char,
    pub len: size_t,
    pub clip: ::core::ffi::c_char,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct input_table_entry {
    pub ch: ::core::ffi::c_int,
    pub interm: *const ::core::ffi::c_char,
    pub r#type: ::core::ffi::c_int,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct input_esc_type(pub ::core::ffi::c_uint);
impl input_esc_type {
    pub const INPUT_ESC_DECALN: Self = Self(0);
    pub const INPUT_ESC_DECKPAM: Self = Self(1);
    pub const INPUT_ESC_DECKPNM: Self = Self(2);
    pub const INPUT_ESC_DECRC: Self = Self(3);
    pub const INPUT_ESC_DECSC: Self = Self(4);
    pub const INPUT_ESC_HTS: Self = Self(5);
    pub const INPUT_ESC_IND: Self = Self(6);
    pub const INPUT_ESC_NEL: Self = Self(7);
    pub const INPUT_ESC_RI: Self = Self(8);
    pub const INPUT_ESC_RIS: Self = Self(9);
    pub const INPUT_ESC_SCSG0_OFF: Self = Self(10);
    pub const INPUT_ESC_SCSG0_ON: Self = Self(11);
    pub const INPUT_ESC_SCSG1_OFF: Self = Self(12);
    pub const INPUT_ESC_SCSG1_ON: Self = Self(13);
    pub const INPUT_ESC_ST: Self = Self(14);
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct input_csi_type(pub ::core::ffi::c_uint);
impl input_csi_type {
    pub const INPUT_CSI_CBT: Self = Self(0);
    pub const INPUT_CSI_CNL: Self = Self(1);
    pub const INPUT_CSI_CPL: Self = Self(2);
    pub const INPUT_CSI_CUB: Self = Self(3);
    pub const INPUT_CSI_CUD: Self = Self(4);
    pub const INPUT_CSI_CUF: Self = Self(5);
    pub const INPUT_CSI_CUP: Self = Self(6);
    pub const INPUT_CSI_CUU: Self = Self(7);
    pub const INPUT_CSI_DA: Self = Self(8);
    pub const INPUT_CSI_DA_TWO: Self = Self(9);
    pub const INPUT_CSI_DCH: Self = Self(10);
    pub const INPUT_CSI_DECSCUSR: Self = Self(11);
    pub const INPUT_CSI_DECSTBM: Self = Self(12);
    pub const INPUT_CSI_DL: Self = Self(13);
    pub const INPUT_CSI_DSR: Self = Self(14);
    pub const INPUT_CSI_DSR_PRIVATE: Self = Self(15);
    pub const INPUT_CSI_ECH: Self = Self(16);
    pub const INPUT_CSI_ED: Self = Self(17);
    pub const INPUT_CSI_EL: Self = Self(18);
    pub const INPUT_CSI_HPA: Self = Self(19);
    pub const INPUT_CSI_ICH: Self = Self(20);
    pub const INPUT_CSI_IL: Self = Self(21);
    pub const INPUT_CSI_MODOFF: Self = Self(22);
    pub const INPUT_CSI_MODSET: Self = Self(23);
    pub const INPUT_CSI_QUERY: Self = Self(24);
    pub const INPUT_CSI_QUERY_PRIVATE: Self = Self(25);
    pub const INPUT_CSI_RCP: Self = Self(26);
    pub const INPUT_CSI_REP: Self = Self(27);
    pub const INPUT_CSI_RM: Self = Self(28);
    pub const INPUT_CSI_RM_PRIVATE: Self = Self(29);
    pub const INPUT_CSI_SCP: Self = Self(30);
    pub const INPUT_CSI_SD: Self = Self(31);
    pub const INPUT_CSI_SGR: Self = Self(32);
    pub const INPUT_CSI_SM: Self = Self(33);
    pub const INPUT_CSI_SM_GRAPHICS: Self = Self(34);
    pub const INPUT_CSI_SM_PRIVATE: Self = Self(35);
    pub const INPUT_CSI_SU: Self = Self(36);
    pub const INPUT_CSI_TBC: Self = Self(37);
    pub const INPUT_CSI_VPA: Self = Self(38);
    pub const INPUT_CSI_WINOPS: Self = Self(39);
    pub const INPUT_CSI_XDA: Self = Self(40);
}
pub use crate::platform::libc_bindings::INT_MAX;
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const MODE_INSERT: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const MODE_KCURSOR: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const MODE_KKEYPAD: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const MODE_WRAP: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const MODE_MOUSE_STANDARD: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const MODE_MOUSE_BUTTON: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const MODE_CURSOR_BLINKING: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const MODE_MOUSE_UTF8: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const MODE_MOUSE_SGR: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const MODE_BRACKETPASTE: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const MODE_FOCUSON: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const MODE_MOUSE_ALL: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const MODE_ORIGIN: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const MODE_CRLF: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const MODE_KEYS_EXTENDED: ::core::ffi::c_int = 0x8000 as ::core::ffi::c_int;
pub const MODE_CURSOR_VERY_VISIBLE: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const MODE_CURSOR_BLINKING_SET: ::core::ffi::c_int = 0x20000 as ::core::ffi::c_int;
pub const MODE_KEYS_EXTENDED_2: ::core::ffi::c_int = 0x40000 as ::core::ffi::c_int;
pub const MODE_THEME_UPDATES: ::core::ffi::c_int = 0x80000 as ::core::ffi::c_int;
pub const MODE_SYNC: ::core::ffi::c_int = 0x100000 as ::core::ffi::c_int;
pub const ALL_MOUSE_MODES: ::core::ffi::c_int =
    MODE_MOUSE_STANDARD | MODE_MOUSE_BUTTON | MODE_MOUSE_ALL;
pub const EXTENDED_KEY_MODES: ::core::ffi::c_int = MODE_KEYS_EXTENDED | MODE_KEYS_EXTENDED_2;
pub const COLOUR_FLAG_256: ::core::ffi::c_int = 0x1000000 as ::core::ffi::c_int;
pub const GRID_ATTR_BRIGHT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const GRID_ATTR_DIM: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const GRID_ATTR_BLINK: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const GRID_ATTR_REVERSE: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const GRID_ATTR_HIDDEN: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const GRID_ATTR_ITALICS: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const GRID_ATTR_CHARSET: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const GRID_ATTR_STRIKETHROUGH: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_2: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_3: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_4: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const GRID_ATTR_UNDERSCORE_5: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const GRID_ATTR_OVERLINE: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const GRID_ATTR_ALL_UNDERSCORE: ::core::ffi::c_int = GRID_ATTR_UNDERSCORE
    | GRID_ATTR_UNDERSCORE_2
    | GRID_ATTR_UNDERSCORE_3
    | GRID_ATTR_UNDERSCORE_4
    | GRID_ATTR_UNDERSCORE_5;
pub const GRID_LINE_START_PROMPT: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const GRID_LINE_SECOND_PROMPT: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const GRID_LINE_START_COMMAND: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const GRID_LINE_START_OUTPUT: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const GRID_LINE_END_OUTPUT: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const PANE_CHANGED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const PANE_UNSEENCHANGES: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const PANE_CMDRUNNING: ::core::ffi::c_int = 0x20000 as ::core::ffi::c_int;
pub const PANE_ACTIVITY: ::core::ffi::c_int = 0x40000 as ::core::ffi::c_int;
pub const WINDOW_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TTY_STARTED: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_UNATTACHEDFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const INPUT_BUF_DEFAULT_SIZE: ::core::ffi::c_int = 1048576 as ::core::ffi::c_int;
pub const INPUT_REQUEST_TIMEOUT: ::core::ffi::c_int = 500 as ::core::ffi::c_int;
pub const INPUT_BUF_START: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
pub const INPUT_DISCARD: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const INPUT_LAST: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
static mut input_esc_table: [input_table_entry; 15] = [
    input_table_entry {
        ch: '0' as ::core::ffi::c_int,
        interm: b"(\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_SCSG0_ON.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: '0' as ::core::ffi::c_int,
        interm: b")\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_SCSG1_ON.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: '7' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_DECSC.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: '8' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_DECRC.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: '8' as ::core::ffi::c_int,
        interm: b"#\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_DECALN.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: '=' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_DECKPAM.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: '>' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_DECKPNM.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'B' as ::core::ffi::c_int,
        interm: b"(\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_SCSG0_OFF.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'B' as ::core::ffi::c_int,
        interm: b")\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_SCSG1_OFF.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'D' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_IND.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'E' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_NEL.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'H' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_HTS.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'M' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_RI.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: '\\' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_ST.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'c' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_esc_type::INPUT_ESC_RIS.0 as ::core::ffi::c_int,
    },
];
static mut input_csi_table: [input_table_entry; 43] = [
    input_table_entry {
        ch: '@' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_ICH.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'A' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_CUU.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'B' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_CUD.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'C' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_CUF.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'D' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_CUB.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'E' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_CNL.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'F' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_CPL.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'G' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_HPA.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'H' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_CUP.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'J' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_ED.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'K' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_EL.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'L' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_IL.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'M' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_DL.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'P' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_DCH.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'S' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_SU.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'S' as ::core::ffi::c_int,
        interm: b"?\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_SM_GRAPHICS.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'T' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_SD.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'X' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_ECH.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'Z' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_CBT.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: '`' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_HPA.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'b' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_REP.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'c' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_DA.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'c' as ::core::ffi::c_int,
        interm: b">\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_DA_TWO.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'd' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_VPA.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'f' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_CUP.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'g' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_TBC.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'h' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_SM.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'h' as ::core::ffi::c_int,
        interm: b"?\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_SM_PRIVATE.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'l' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_RM.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'l' as ::core::ffi::c_int,
        interm: b"?\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_RM_PRIVATE.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'm' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_SGR.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'm' as ::core::ffi::c_int,
        interm: b">\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_MODSET.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'n' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_DSR.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'n' as ::core::ffi::c_int,
        interm: b">\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_MODOFF.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'n' as ::core::ffi::c_int,
        interm: b"?\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_DSR_PRIVATE.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'p' as ::core::ffi::c_int,
        interm: b"$\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_QUERY.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'p' as ::core::ffi::c_int,
        interm: b"?$\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_QUERY_PRIVATE.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'q' as ::core::ffi::c_int,
        interm: b" \0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_DECSCUSR.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'q' as ::core::ffi::c_int,
        interm: b">\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_XDA.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'r' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_DECSTBM.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 's' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_SCP.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 't' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_WINOPS.0 as ::core::ffi::c_int,
    },
    input_table_entry {
        ch: 'u' as ::core::ffi::c_int,
        interm: b"\0".as_ptr() as *const ::core::ffi::c_char,
        r#type: input_csi_type::INPUT_CSI_RCP.0 as ::core::ffi::c_int,
    },
];
static mut input_state_ground: input_state = input_state {
    name: b"ground\0".as_ptr() as *const ::core::ffi::c_char,
    enter: Some(input_ground as unsafe extern "C" fn(*mut input_ctx) -> ()),
    exit: None,
    transitions: &raw const input_state_ground_table as *const input_transition,
};
static mut input_state_esc_enter: input_state = input_state {
    name: b"esc_enter\0".as_ptr() as *const ::core::ffi::c_char,
    enter: Some(input_clear as unsafe extern "C" fn(*mut input_ctx) -> ()),
    exit: None,
    transitions: &raw const input_state_esc_enter_table as *const input_transition,
};
static mut input_state_esc_intermediate: input_state = input_state {
    name: b"esc_intermediate\0".as_ptr() as *const ::core::ffi::c_char,
    enter: None,
    exit: None,
    transitions: &raw const input_state_esc_intermediate_table as *const input_transition,
};
static mut input_state_csi_enter: input_state = input_state {
    name: b"csi_enter\0".as_ptr() as *const ::core::ffi::c_char,
    enter: Some(input_clear as unsafe extern "C" fn(*mut input_ctx) -> ()),
    exit: None,
    transitions: &raw const input_state_csi_enter_table as *const input_transition,
};
static mut input_state_csi_parameter: input_state = input_state {
    name: b"csi_parameter\0".as_ptr() as *const ::core::ffi::c_char,
    enter: None,
    exit: None,
    transitions: &raw const input_state_csi_parameter_table as *const input_transition,
};
static mut input_state_csi_intermediate: input_state = input_state {
    name: b"csi_intermediate\0".as_ptr() as *const ::core::ffi::c_char,
    enter: None,
    exit: None,
    transitions: &raw const input_state_csi_intermediate_table as *const input_transition,
};
static mut input_state_csi_ignore: input_state = input_state {
    name: b"csi_ignore\0".as_ptr() as *const ::core::ffi::c_char,
    enter: None,
    exit: None,
    transitions: &raw const input_state_csi_ignore_table as *const input_transition,
};
static mut input_state_dcs_enter: input_state = input_state {
    name: b"dcs_enter\0".as_ptr() as *const ::core::ffi::c_char,
    enter: Some(input_enter_dcs as unsafe extern "C" fn(*mut input_ctx) -> ()),
    exit: None,
    transitions: &raw const input_state_dcs_enter_table as *const input_transition,
};
static mut input_state_dcs_parameter: input_state = input_state {
    name: b"dcs_parameter\0".as_ptr() as *const ::core::ffi::c_char,
    enter: None,
    exit: None,
    transitions: &raw const input_state_dcs_parameter_table as *const input_transition,
};
static mut input_state_dcs_intermediate: input_state = input_state {
    name: b"dcs_intermediate\0".as_ptr() as *const ::core::ffi::c_char,
    enter: None,
    exit: None,
    transitions: &raw const input_state_dcs_intermediate_table as *const input_transition,
};
static mut input_state_dcs_handler: input_state = input_state {
    name: b"dcs_handler\0".as_ptr() as *const ::core::ffi::c_char,
    enter: None,
    exit: None,
    transitions: &raw const input_state_dcs_handler_table as *const input_transition,
};
static mut input_state_dcs_escape: input_state = input_state {
    name: b"dcs_escape\0".as_ptr() as *const ::core::ffi::c_char,
    enter: None,
    exit: None,
    transitions: &raw const input_state_dcs_escape_table as *const input_transition,
};
static mut input_state_dcs_ignore: input_state = input_state {
    name: b"dcs_ignore\0".as_ptr() as *const ::core::ffi::c_char,
    enter: None,
    exit: None,
    transitions: &raw const input_state_dcs_ignore_table as *const input_transition,
};
static mut input_state_osc_string: input_state = input_state {
    name: b"osc_string\0".as_ptr() as *const ::core::ffi::c_char,
    enter: Some(input_enter_osc as unsafe extern "C" fn(*mut input_ctx) -> ()),
    exit: Some(input_exit_osc as unsafe extern "C" fn(*mut input_ctx) -> ()),
    transitions: &raw const input_state_osc_string_table as *const input_transition,
};
static mut input_state_apc_string: input_state = input_state {
    name: b"apc_string\0".as_ptr() as *const ::core::ffi::c_char,
    enter: Some(input_enter_apc as unsafe extern "C" fn(*mut input_ctx) -> ()),
    exit: Some(input_exit_apc as unsafe extern "C" fn(*mut input_ctx) -> ()),
    transitions: &raw const input_state_apc_string_table as *const input_transition,
};
static mut input_state_rename_string: input_state = input_state {
    name: b"rename_string\0".as_ptr() as *const ::core::ffi::c_char,
    enter: Some(input_enter_rename as unsafe extern "C" fn(*mut input_ctx) -> ()),
    exit: Some(input_exit_rename as unsafe extern "C" fn(*mut input_ctx) -> ()),
    transitions: &raw const input_state_rename_string_table as *const input_transition,
};
static mut input_state_consume_st: input_state = input_state {
    name: b"consume_st\0".as_ptr() as *const ::core::ffi::c_char,
    enter: Some(input_enter_rename as unsafe extern "C" fn(*mut input_ctx) -> ()),
    exit: None,
    transitions: &raw const input_state_consume_st_table as *const input_transition,
};
static mut input_state_ground_table: [input_transition; 10] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0x7e as ::core::ffi::c_int,
        handler: Some(input_print as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x7f as ::core::ffi::c_int,
        last: 0x7f as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x80 as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: Some(
            input_top_bit_set as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_esc_enter_table: [input_transition; 23] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0x2f as ::core::ffi::c_int,
        handler: Some(
            input_intermediate as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_esc_intermediate,
    },
    input_transition {
        first: 0x30 as ::core::ffi::c_int,
        last: 0x4f as ::core::ffi::c_int,
        handler: Some(
            input_esc_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x50 as ::core::ffi::c_int,
        last: 0x50 as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_dcs_enter,
    },
    input_transition {
        first: 0x51 as ::core::ffi::c_int,
        last: 0x57 as ::core::ffi::c_int,
        handler: Some(
            input_esc_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x58 as ::core::ffi::c_int,
        last: 0x58 as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_consume_st,
    },
    input_transition {
        first: 0x59 as ::core::ffi::c_int,
        last: 0x59 as ::core::ffi::c_int,
        handler: Some(
            input_esc_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x5a as ::core::ffi::c_int,
        last: 0x5a as ::core::ffi::c_int,
        handler: Some(
            input_esc_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x5b as ::core::ffi::c_int,
        last: 0x5b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_csi_enter,
    },
    input_transition {
        first: 0x5c as ::core::ffi::c_int,
        last: 0x5c as ::core::ffi::c_int,
        handler: Some(
            input_esc_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x5d as ::core::ffi::c_int,
        last: 0x5d as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_osc_string,
    },
    input_transition {
        first: 0x5e as ::core::ffi::c_int,
        last: 0x5e as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_consume_st,
    },
    input_transition {
        first: 0x5f as ::core::ffi::c_int,
        last: 0x5f as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_apc_string,
    },
    input_transition {
        first: 0x60 as ::core::ffi::c_int,
        last: 0x6a as ::core::ffi::c_int,
        handler: Some(
            input_esc_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x6b as ::core::ffi::c_int,
        last: 0x6b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_rename_string,
    },
    input_transition {
        first: 0x6c as ::core::ffi::c_int,
        last: 0x7e as ::core::ffi::c_int,
        handler: Some(
            input_esc_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x7f as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_esc_intermediate_table: [input_transition; 10] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0x2f as ::core::ffi::c_int,
        handler: Some(
            input_intermediate as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x30 as ::core::ffi::c_int,
        last: 0x7e as ::core::ffi::c_int,
        handler: Some(
            input_esc_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x7f as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_csi_enter_table: [input_transition; 14] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0x2f as ::core::ffi::c_int,
        handler: Some(
            input_intermediate as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_csi_intermediate,
    },
    input_transition {
        first: 0x30 as ::core::ffi::c_int,
        last: 0x39 as ::core::ffi::c_int,
        handler: Some(
            input_parameter as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_csi_parameter,
    },
    input_transition {
        first: 0x3a as ::core::ffi::c_int,
        last: 0x3a as ::core::ffi::c_int,
        handler: Some(
            input_parameter as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_csi_parameter,
    },
    input_transition {
        first: 0x3b as ::core::ffi::c_int,
        last: 0x3b as ::core::ffi::c_int,
        handler: Some(
            input_parameter as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_csi_parameter,
    },
    input_transition {
        first: 0x3c as ::core::ffi::c_int,
        last: 0x3f as ::core::ffi::c_int,
        handler: Some(
            input_intermediate as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_csi_parameter,
    },
    input_transition {
        first: 0x40 as ::core::ffi::c_int,
        last: 0x7e as ::core::ffi::c_int,
        handler: Some(
            input_csi_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x7f as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_csi_parameter_table: [input_transition; 14] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0x2f as ::core::ffi::c_int,
        handler: Some(
            input_intermediate as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_csi_intermediate,
    },
    input_transition {
        first: 0x30 as ::core::ffi::c_int,
        last: 0x39 as ::core::ffi::c_int,
        handler: Some(
            input_parameter as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x3a as ::core::ffi::c_int,
        last: 0x3a as ::core::ffi::c_int,
        handler: Some(
            input_parameter as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x3b as ::core::ffi::c_int,
        last: 0x3b as ::core::ffi::c_int,
        handler: Some(
            input_parameter as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x3c as ::core::ffi::c_int,
        last: 0x3f as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_csi_ignore,
    },
    input_transition {
        first: 0x40 as ::core::ffi::c_int,
        last: 0x7e as ::core::ffi::c_int,
        handler: Some(
            input_csi_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x7f as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_csi_intermediate_table: [input_transition; 11] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0x2f as ::core::ffi::c_int,
        handler: Some(
            input_intermediate as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x30 as ::core::ffi::c_int,
        last: 0x3f as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_csi_ignore,
    },
    input_transition {
        first: 0x40 as ::core::ffi::c_int,
        last: 0x7e as ::core::ffi::c_int,
        handler: Some(
            input_csi_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x7f as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_csi_ignore_table: [input_transition; 10] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0x3f as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x40 as ::core::ffi::c_int,
        last: 0x7e as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x7f as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_dcs_enter_table: [input_transition; 14] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0x2f as ::core::ffi::c_int,
        handler: Some(
            input_intermediate as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_dcs_intermediate,
    },
    input_transition {
        first: 0x30 as ::core::ffi::c_int,
        last: 0x39 as ::core::ffi::c_int,
        handler: Some(
            input_parameter as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_dcs_parameter,
    },
    input_transition {
        first: 0x3a as ::core::ffi::c_int,
        last: 0x3a as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_dcs_ignore,
    },
    input_transition {
        first: 0x3b as ::core::ffi::c_int,
        last: 0x3b as ::core::ffi::c_int,
        handler: Some(
            input_parameter as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_dcs_parameter,
    },
    input_transition {
        first: 0x3c as ::core::ffi::c_int,
        last: 0x3f as ::core::ffi::c_int,
        handler: Some(
            input_intermediate as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_dcs_parameter,
    },
    input_transition {
        first: 0x40 as ::core::ffi::c_int,
        last: 0x7e as ::core::ffi::c_int,
        handler: Some(input_input as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: &raw const input_state_dcs_handler,
    },
    input_transition {
        first: 0x7f as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_dcs_parameter_table: [input_transition; 14] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0x2f as ::core::ffi::c_int,
        handler: Some(
            input_intermediate as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_dcs_intermediate,
    },
    input_transition {
        first: 0x30 as ::core::ffi::c_int,
        last: 0x39 as ::core::ffi::c_int,
        handler: Some(
            input_parameter as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x3a as ::core::ffi::c_int,
        last: 0x3a as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_dcs_ignore,
    },
    input_transition {
        first: 0x3b as ::core::ffi::c_int,
        last: 0x3b as ::core::ffi::c_int,
        handler: Some(
            input_parameter as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x3c as ::core::ffi::c_int,
        last: 0x3f as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_dcs_ignore,
    },
    input_transition {
        first: 0x40 as ::core::ffi::c_int,
        last: 0x7e as ::core::ffi::c_int,
        handler: Some(input_input as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: &raw const input_state_dcs_handler,
    },
    input_transition {
        first: 0x7f as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_dcs_intermediate_table: [input_transition; 11] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0x2f as ::core::ffi::c_int,
        handler: Some(
            input_intermediate as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x30 as ::core::ffi::c_int,
        last: 0x3f as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_dcs_ignore,
    },
    input_transition {
        first: 0x40 as ::core::ffi::c_int,
        last: 0x7e as ::core::ffi::c_int,
        handler: Some(input_input as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: &raw const input_state_dcs_handler,
    },
    input_transition {
        first: 0x7f as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_dcs_handler_table: [input_transition; 4] = [
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(input_input as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_dcs_escape,
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: Some(input_input as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_dcs_escape_table: [input_transition; 4] = [
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x5b as ::core::ffi::c_int,
        handler: Some(input_input as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: &raw const input_state_dcs_handler,
    },
    input_transition {
        first: 0x5c as ::core::ffi::c_int,
        last: 0x5c as ::core::ffi::c_int,
        handler: Some(
            input_dcs_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x5d as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: Some(input_input as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: &raw const input_state_dcs_handler,
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_dcs_ignore_table: [input_transition; 8] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_osc_string_table: [input_transition; 10] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x6 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x7 as ::core::ffi::c_int,
        last: 0x7 as ::core::ffi::c_int,
        handler: Some(input_end_bel as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x8 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: Some(input_input as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_apc_string_table: [input_transition; 8] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: Some(input_input as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_rename_string_table: [input_transition; 8] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: Some(input_input as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int),
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_state_consume_st_table: [input_transition; 8] = [
    input_transition {
        first: 0x18 as ::core::ffi::c_int,
        last: 0x18 as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1a as ::core::ffi::c_int,
        last: 0x1a as ::core::ffi::c_int,
        handler: Some(
            input_c0_dispatch as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
        ),
        state: &raw const input_state_ground,
    },
    input_transition {
        first: 0x1b as ::core::ffi::c_int,
        last: 0x1b as ::core::ffi::c_int,
        handler: None,
        state: &raw const input_state_esc_enter,
    },
    input_transition {
        first: 0 as ::core::ffi::c_int,
        last: 0x17 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x19 as ::core::ffi::c_int,
        last: 0x19 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x1c as ::core::ffi::c_int,
        last: 0x1f as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: 0x20 as ::core::ffi::c_int,
        last: 0xff as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
    input_transition {
        first: -1 as ::core::ffi::c_int,
        last: -1 as ::core::ffi::c_int,
        handler: None,
        state: ::core::ptr::null::<input_state>(),
    },
];
static mut input_buffer_size: size_t = INPUT_BUF_DEFAULT_SIZE as size_t;

struct InputDeadlineState {
    core: CoreHandle,
    owner: InputDeadlineOwner,
    registered: Cell<bool>,
    ground_order: DeadlineDispatchOrder,
    ground_revision: Cell<Option<DeadlineRevision>>,
    request_order: DeadlineDispatchOrder,
    request_revision: Cell<Option<DeadlineRevision>>,
}

#[repr(C, align(64))]
struct InputContextAllocation {
    context: input_ctx,
    native: InputNative,
}

struct InputNative {
    deadline_state: InputDeadlineState,
    replies: RefCell<Option<Vec<u8>>>,
    since_ground: Buffer,
}

#[derive(Default)]
pub(crate) struct InputContexts {
    active: Vec<DriverInputContext>,
}

struct DriverInputContext {
    owner: InputDeadlineOwner,
    context: NonNull<input_ctx>,
}

impl InputDeadlineState {
    fn new(
        core: CoreHandle,
        owner: InputDeadlineOwner,
        orders: [DeadlineDispatchOrder; 2],
    ) -> Self {
        Self {
            core,
            owner,
            registered: Cell::new(true),
            ground_order: orders[0],
            ground_revision: Cell::new(None),
            request_order: orders[1],
            request_revision: Cell::new(None),
        }
    }
}

impl Drop for InputDeadlineState {
    fn drop(&mut self) {
        input_unregister_deadlines(self);
    }
}

impl InputContextAllocation {
    unsafe fn new(core: CoreHandle) -> Box<Self> {
        let size = ::core::mem::size_of::<Self>();
        let mut allocation = Box::<Self>::try_new_uninit().unwrap_or_else(|_| {
            *__errno_location() = ENOMEM;
            fatal(
                b"xcalloc: allocating %zu bytes\0".as_ptr() as *const ::core::ffi::c_char,
                size,
            )
        });
        let allocation_ptr = allocation.as_mut_ptr();
        ::core::ptr::addr_of_mut!((*allocation_ptr).context)
            .write(::core::mem::MaybeUninit::<input_ctx>::zeroed().assume_init());
        let context = NonNull::new_unchecked(&raw mut (*allocation_ptr).context);
        let (owner, orders) = core
            .try_register_input_context(context)
            .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
        ::core::ptr::addr_of_mut!((*allocation_ptr).native).write(InputNative {
            deadline_state: InputDeadlineState::new(core, owner, orders),
            replies: RefCell::new(None),
            since_ground: Buffer::new(),
        });
        allocation.assume_init()
    }
}

impl InputContexts {
    pub(crate) fn try_register(
        &mut self,
        owner: InputDeadlineOwner,
        context: NonNull<input_ctx>,
    ) -> Result<(), crate::runtime::deadline::DeadlineRegistrationError> {
        self.active
            .try_reserve(1)
            .map_err(|_| crate::runtime::deadline::DeadlineRegistrationError::OutOfMemory)?;
        self.active.push(DriverInputContext { owner, context });
        Ok(())
    }

    pub(crate) fn context(&self, owner: InputDeadlineOwner) -> Option<NonNull<input_ctx>> {
        self.active
            .iter()
            .find(|context| context.owner == owner)
            .map(|context| context.context)
    }

    pub(crate) fn remove(&mut self, owner: InputDeadlineOwner) -> bool {
        let Some(index) = self
            .active
            .iter()
            .position(|context| context.owner == owner)
        else {
            return false;
        };
        self.active.swap_remove(index);
        true
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.active.len()
    }
}

unsafe fn input_arm_deadline(ictx: *mut input_ctx, kind: DeadlineKind, at: Instant) {
    let state = input_deadline_state(ictx);
    let (order, revision) = match kind {
        DeadlineKind::InputGround => (state.ground_order, &state.ground_revision),
        DeadlineKind::InputRequest => (state.request_order, &state.request_revision),
        _ => unreachable!("non-input deadline routed through input parser"),
    };
    revision.set(Some(
        state
            .core
            .try_arm(DeadlineOwner::Input(state.owner), kind, order, at)
            .unwrap_or_else(|_| unsafe { fatalx(b"out of memory\0".as_ptr().cast()) }),
    ));
}

unsafe fn input_cancel_deadline(ictx: *mut input_ctx, kind: DeadlineKind) {
    let state = input_deadline_state(ictx);
    state.core.disarm(DeadlineOwner::Input(state.owner), kind);
    match kind {
        DeadlineKind::InputGround => state.ground_revision.set(None),
        DeadlineKind::InputRequest => state.request_revision.set(None),
        _ => unreachable!("non-input deadline routed through input parser"),
    }
}

pub(crate) unsafe fn input_handle_deadline(core: CoreHandle, due: DueDeadline) {
    let DeadlineOwner::Input(owner) = due.owner else {
        return;
    };
    let Some(context) = core.input_context(owner) else {
        return;
    };
    let state = input_deadline_state(context.as_ptr());
    let revision = match due.kind {
        DeadlineKind::InputGround => &state.ground_revision,
        DeadlineKind::InputRequest => &state.request_revision,
        _ => return,
    };
    if revision.get() != Some(due.revision) {
        return;
    }
    revision.set(None);
    match due.kind {
        DeadlineKind::InputGround => input_ground_timer_callback(0, 0, context.as_ptr().cast()),
        DeadlineKind::InputRequest => input_request_timer_callback(0, 0, context.as_ptr().cast()),
        _ => unreachable!("non-input deadline dispatched to input parser"),
    }
}
unsafe extern "C" fn input_table_compare(
    mut key: *const ::core::ffi::c_void,
    mut value: *const ::core::ffi::c_void,
) -> ::core::ffi::c_int {
    let mut ictx: *const input_ctx = key as *const input_ctx;
    let mut entry: *const input_table_entry = value as *const input_table_entry;
    if (*ictx).ch != (*entry).ch {
        return (*ictx).ch - (*entry).ch;
    }
    return strcmp(
        &raw const (*ictx).interm_buf as *const u_char as *const ::core::ffi::c_char,
        (*entry).interm,
    );
}
unsafe extern "C" fn input_stop_utf8(mut ictx: *mut input_ctx) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    static mut rc: utf8_data = unsafe {
        utf8_data {
            data: ::core::mem::transmute::<[u8; 32], [u_char; 32]>(
                *b"\xEF\xBF\xBD\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            ),
            have: 3 as u_char,
            size: 3 as u_char,
            width: 1 as u_char,
        }
    };
    if (*ictx).utf8started != 0 {
        utf8_copy(&raw mut (*ictx).cell.cell.data, &raw mut rc);
        screen_write_collect_add(sctx, &raw mut (*ictx).cell.cell);
    }
    (*ictx).utf8started = 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_fire_pane_title_changed(
    mut wp: *mut window_pane,
    mut title: *const ::core::ffi::c_char,
) {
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
    ep = event_payload_create();
    cmd_find_from_pane(&raw mut fs, wp, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).window,
    );
    event_payload_set_string(ep, c"new_title".as_ptr(), |value| value.c_str(title));
    events_fire(
        b"pane-title-changed\0".as_ptr() as *const ::core::ffi::c_char,
        ep,
    );
}
unsafe extern "C" fn input_ground_timer_callback(
    _fd: ::core::ffi::c_int,
    _events: ::core::ffi::c_short,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut ictx: *mut input_ctx = arg as *mut input_ctx;
    log_debug(
        b"%s: %s expired\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_ground_timer_callback\0".as_ptr() as *const ::core::ffi::c_char,
        (*(*ictx).state).name,
    );
    input_reset(ictx, 0 as ::core::ffi::c_int);
}
unsafe extern "C" fn input_start_ground_timer(mut ictx: *mut input_ctx) {
    input_arm_deadline(
        ictx,
        DeadlineKind::InputGround,
        Instant::now() + Duration::from_secs(5),
    );
}
unsafe extern "C" fn input_reset_cell(mut ictx: *mut input_ctx) {
    memcpy(
        &raw mut (*ictx).cell.cell as *mut ::core::ffi::c_void,
        &raw const grid_default_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<grid_cell>(),
    );
    (*ictx).cell.set = 0 as ::core::ffi::c_int;
    (*ictx).cell.g1set = 0 as ::core::ffi::c_int;
    (*ictx).cell.g0set = (*ictx).cell.g1set;
    memcpy(
        &raw mut (*ictx).old_cell as *mut ::core::ffi::c_void,
        &raw mut (*ictx).cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<input_cell>(),
    );
    (*ictx).old_cx = 0 as u_int;
    (*ictx).old_cy = 0 as u_int;
}
unsafe extern "C" fn input_save_state(mut ictx: *mut input_ctx) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut s: *mut screen = (*sctx).s;
    memcpy(
        &raw mut (*ictx).old_cell as *mut ::core::ffi::c_void,
        &raw mut (*ictx).cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<input_cell>(),
    );
    (*ictx).old_cx = (*s).cx;
    (*ictx).old_cy = (*s).cy;
    (*ictx).old_mode = (*s).mode;
}
unsafe extern "C" fn input_restore_state(mut ictx: *mut input_ctx) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    memcpy(
        &raw mut (*ictx).cell as *mut ::core::ffi::c_void,
        &raw mut (*ictx).old_cell as *const ::core::ffi::c_void,
        ::core::mem::size_of::<input_cell>(),
    );
    if (*ictx).old_mode & MODE_ORIGIN != 0 {
        screen_write_mode_set(sctx, MODE_ORIGIN);
    } else {
        screen_write_mode_clear(sctx, MODE_ORIGIN);
    }
    screen_write_cursormove(
        sctx,
        (*ictx).old_cx as ::core::ffi::c_int,
        (*ictx).old_cy as ::core::ffi::c_int,
        0 as ::core::ffi::c_int,
    );
}
const INPUT_CTX_ALIGNMENT: size_t = ::core::mem::align_of::<InputContextAllocation>();
unsafe fn input_deadline_state(ictx: *mut input_ctx) -> &'static InputDeadlineState {
    &(*ictx.cast::<InputContextAllocation>())
        .native
        .deadline_state
}

fn input_unregister_deadlines(state: &InputDeadlineState) {
    if state.registered.replace(false) {
        unsafe { state.core.remove_input_context(state.owner) };
    }
}

pub(crate) unsafe fn input_init(
    core: CoreHandle,
    mut wp: *mut window_pane,
    mut palette: *mut colour_palette,
    mut c: *mut client,
) -> *mut input_ctx {
    let mut allocation = InputContextAllocation::new(core);
    let ictx = &raw mut allocation.context;
    (*ictx).wp = wp;
    (*ictx).palette = palette;
    (*ictx).c = c;
    (*ictx).input_space = INPUT_BUF_START as size_t;
    (*ictx).input_buf = xmalloc(INPUT_BUF_START as size_t) as *mut u_char;
    (*ictx).requests.tqh_first = ::core::ptr::null_mut::<input_request>();
    (*ictx).requests.tqh_last = &raw mut (*ictx).requests.tqh_first;
    input_reset(ictx, 0 as ::core::ffi::c_int);
    let _allocation = Box::into_raw(allocation);
    ictx
}

pub unsafe fn input_init_bytes(
    core: CoreHandle,
    wp: *mut window_pane,
    palette: *mut colour_palette,
    c: *mut client,
) -> *mut input_ctx {
    let ictx = input_init(core, wp, palette, c);
    *(*ictx.cast::<InputContextAllocation>())
        .native
        .replies
        .borrow_mut() = Some(Vec::new());
    ictx
}

pub unsafe fn input_take_replies(ictx: *mut input_ctx) -> Vec<u8> {
    (*ictx.cast::<InputContextAllocation>())
        .native
        .replies
        .borrow_mut()
        .as_mut()
        .map(std::mem::take)
        .unwrap_or_default()
}
pub(crate) unsafe fn input_free(mut ictx: *mut input_ctx) {
    let allocation = Box::from_raw(ictx.cast::<InputContextAllocation>());
    let mut ir: *mut input_request = ::core::ptr::null_mut::<input_request>();
    let mut ir1: *mut input_request = ::core::ptr::null_mut::<input_request>();
    let mut i: u_int = 0;
    input_unregister_deadlines(input_deadline_state(ictx));
    i = 0 as u_int;
    while i < (*ictx).param_list_len {
        if (*ictx).param_list[i as usize].r#type.0 == C2Rust_Unnamed_33::INPUT_STRING.0 {
            free((*ictx).param_list[i as usize].c2rust_unnamed.str as *mut ::core::ffi::c_void);
        }
        i = i.wrapping_add(1);
    }
    ir = (*ictx).requests.tqh_first as *mut input_request;
    while !ir.is_null() && {
        ir1 = (*ir).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        input_free_request(ir);
        ir = ir1;
    }
    free((*ictx).input_buf as *mut ::core::ffi::c_void);
    screen_write_stop_sync((*ictx).wp);
    drop(allocation);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_reset(mut ictx: *mut input_ctx, mut clear: ::core::ffi::c_int) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut wp: *mut window_pane = (*ictx).wp;
    input_reset_cell(ictx);
    if clear != 0 && !wp.is_null() {
        if (*wp).modes.tqh_first.is_null() {
            screen_write_start_pane(sctx, wp, &raw mut (*wp).base);
        } else {
            screen_write_start(sctx, &raw mut (*wp).base);
        }
        screen_write_reset(sctx);
        screen_write_stop(sctx);
    }
    input_clear(ictx);
    (*ictx).state = &raw const input_state_ground as *const input_state;
    (*ictx).flags = 0 as ::core::ffi::c_int;
}
pub(crate) unsafe fn input_pending(ictx: &input_ctx) -> &[u8] {
    let allocation = (ictx as *const input_ctx).cast::<InputContextAllocation>();
    (*allocation).native.since_ground.as_bytes()
}
unsafe extern "C" fn input_set_state(mut ictx: *mut input_ctx, mut itr: *const input_transition) {
    if (*(*ictx).state).exit.is_some() {
        (*(*ictx).state).exit.expect("non-null function pointer")(ictx);
    }
    (*ictx).state = (*itr).state as *const input_state;
    if (*(*ictx).state).enter.is_some() {
        (*(*ictx).state).enter.expect("non-null function pointer")(ictx);
    }
}
unsafe extern "C" fn input_parse(
    mut ictx: *mut input_ctx,
    mut buf: *const u_char,
    mut len: size_t,
) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut state: *const input_state = ::core::ptr::null::<input_state>();
    let mut itr: *const input_transition = ::core::ptr::null::<input_transition>();
    let mut off: size_t = 0 as size_t;
    while off < len {
        let c2rust_fresh13 = off;
        off = off.wrapping_add(1);
        (*ictx).ch = *buf.offset(c2rust_fresh13 as isize) as ::core::ffi::c_int;
        if (*ictx).state != state
            || itr.is_null()
            || (*ictx).ch < (*itr).first
            || (*ictx).ch > (*itr).last
        {
            itr = (*(*ictx).state).transitions;
            while (*itr).first != -1 as ::core::ffi::c_int
                && (*itr).last != -1 as ::core::ffi::c_int
            {
                if (*ictx).ch >= (*itr).first && (*ictx).ch <= (*itr).last {
                    break;
                }
                itr = itr.offset(1);
            }
            if (*itr).first == -1 as ::core::ffi::c_int || (*itr).last == -1 as ::core::ffi::c_int {
                fatalx(b"no transition from state\0".as_ptr() as *const ::core::ffi::c_char);
            }
        }
        state = (*ictx).state as *const input_state;
        if !(*itr).handler.is_some_and(|handler| {
            std::ptr::fn_addr_eq(
                handler,
                input_print as unsafe extern "C" fn(*mut input_ctx) -> ::core::ffi::c_int,
            )
        }) {
            screen_write_collect_end(sctx);
        }
        if (*itr).handler.is_some()
            && (*itr).handler.expect("non-null function pointer")(ictx) != 0 as ::core::ffi::c_int
        {
            continue;
        }
        if !(*itr).state.is_null() {
            input_set_state(ictx, itr);
        }
        if (*ictx).state != &raw const input_state_ground {
            let byte = (*ictx).ch as u8;
            drop(
                (*ictx.cast::<InputContextAllocation>())
                    .native
                    .since_ground
                    .append(::core::slice::from_ref(&byte)),
            );
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_parse_pane(mut wp: *mut window_pane) {
    let mut new_data: *mut ::core::ffi::c_void = ::core::ptr::null_mut::<::core::ffi::c_void>();
    let mut new_size: size_t = 0;
    new_data = window_pane_get_new_data(wp, &raw mut (*wp).offset, &raw mut new_size);
    if new_size != 0 as size_t {
        (*wp).last_output_time = time(::core::ptr::null_mut::<time_t>());
    }
    input_parse_buffer(wp, new_data as *const u_char, new_size);
    window_pane_update_used_data(wp, &raw mut (*wp).offset, new_size);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_parse_buffer(
    mut wp: *mut window_pane,
    mut buf: *const u_char,
    mut len: size_t,
) {
    let mut ictx: *mut input_ctx = (*wp).ictx;
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    if len == 0 as size_t {
        return;
    }
    (*wp).output_generation = (*wp).output_generation.wrapping_add(1);
    window_update_activity((*wp).window);
    if !(*wp).flags & PANE_ACTIVITY != 0 {
        (*wp).flags |= PANE_ACTIVITY;
        events_fire_pane(
            b"pane-activity\0".as_ptr() as *const ::core::ffi::c_char,
            wp,
        );
    }
    (*wp).flags |= PANE_CHANGED;
    if !(*wp).modes.tqh_first.is_null() {
        (*wp).flags |= PANE_UNSEENCHANGES;
    }
    if (*wp).modes.tqh_first.is_null() {
        screen_write_start_pane(sctx, wp, &raw mut (*wp).base);
    } else {
        screen_write_start(sctx, &raw mut (*wp).base);
    }
    log_debug(
        b"%s: %%%u %s, %zu bytes: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_parse_buffer\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
        (*(*ictx).state).name,
        len,
        len as ::core::ffi::c_int,
        buf,
    );
    input_parse(ictx, buf, len);
    screen_write_stop(sctx);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_parse_screen(
    mut ictx: *mut input_ctx,
    mut s: *mut screen,
    mut cb: screen_write_init_ctx_cb,
    mut arg: *mut ::core::ffi::c_void,
    mut buf: *const u_char,
    mut len: size_t,
) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    if len == 0 as size_t {
        return;
    }
    screen_write_start_callback(sctx, s, cb, arg);
    input_parse(ictx, buf, len);
    screen_write_stop(sctx);
}
unsafe extern "C" fn input_split(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut ptr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ip: *mut input_param = ::core::ptr::null_mut::<input_param>();
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < (*ictx).param_list_len {
        if (*ictx).param_list[i as usize].r#type.0 == C2Rust_Unnamed_33::INPUT_STRING.0 {
            free((*ictx).param_list[i as usize].c2rust_unnamed.str as *mut ::core::ffi::c_void);
        }
        i = i.wrapping_add(1);
    }
    (*ictx).param_list_len = 0 as u_int;
    if (*ictx).param_len == 0 as size_t {
        return 0 as ::core::ffi::c_int;
    }
    ip = (&raw mut (*ictx).param_list as *mut input_param).offset(0isize);
    ptr = &raw mut (*ictx).param_buf as *mut u_char as *mut ::core::ffi::c_char;
    loop {
        out = strsep(&raw mut ptr, b";\0".as_ptr() as *const ::core::ffi::c_char);
        if out.is_null() {
            break;
        }
        if *out as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            (*ip).r#type = C2Rust_Unnamed_33::INPUT_MISSING;
        } else if !strchr(out, ':' as ::core::ffi::c_int).is_null() {
            (*ip).r#type = C2Rust_Unnamed_33::INPUT_STRING;
            (*ip).c2rust_unnamed.str = xstrdup(out);
        } else {
            (*ip).r#type = C2Rust_Unnamed_33::INPUT_NUMBER;
            (*ip).c2rust_unnamed.num = strtonum(
                out,
                0 as ::core::ffi::c_longlong,
                INT_MAX as ::core::ffi::c_longlong,
                &raw mut errstr,
            ) as ::core::ffi::c_int;
            if !errstr.is_null() {
                return -1 as ::core::ffi::c_int;
            }
        }
        (*ictx).param_list_len = (*ictx).param_list_len.wrapping_add(1);
        ip = (&raw mut (*ictx).param_list as *mut input_param)
            .offset((*ictx).param_list_len as isize);
        if (*ictx).param_list_len as usize
            == ::core::mem::size_of::<[input_param; 24]>()
                .wrapping_div(::core::mem::size_of::<input_param>())
        {
            return -1 as ::core::ffi::c_int;
        }
    }
    i = 0 as u_int;
    while i < (*ictx).param_list_len {
        ip = (&raw mut (*ictx).param_list as *mut input_param).offset(i as isize);
        if (*ip).r#type.0 == C2Rust_Unnamed_33::INPUT_MISSING.0 {
            log_debug(
                b"parameter %u: missing\0".as_ptr() as *const ::core::ffi::c_char,
                i,
            );
        } else if (*ip).r#type.0 == C2Rust_Unnamed_33::INPUT_STRING.0 {
            log_debug(
                b"parameter %u: string %s\0".as_ptr() as *const ::core::ffi::c_char,
                i,
                (*ip).c2rust_unnamed.str,
            );
        } else if (*ip).r#type.0 == C2Rust_Unnamed_33::INPUT_NUMBER.0 {
            log_debug(
                b"parameter %u: number %d\0".as_ptr() as *const ::core::ffi::c_char,
                i,
                (*ip).c2rust_unnamed.num,
            );
        }
        i = i.wrapping_add(1);
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_get(
    mut ictx: *mut input_ctx,
    mut validx: u_int,
    mut minval: ::core::ffi::c_int,
    mut defval: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut ip: *mut input_param = ::core::ptr::null_mut::<input_param>();
    let mut retval: ::core::ffi::c_int = 0;
    if validx >= (*ictx).param_list_len {
        return defval;
    }
    ip = (&raw mut (*ictx).param_list as *mut input_param).offset(validx as isize);
    if (*ip).r#type.0 == C2Rust_Unnamed_33::INPUT_MISSING.0 {
        return defval;
    }
    if (*ip).r#type.0 == C2Rust_Unnamed_33::INPUT_STRING.0 {
        return -1 as ::core::ffi::c_int;
    }
    retval = (*ip).c2rust_unnamed.num;
    if retval < minval {
        return minval;
    }
    return retval;
}
unsafe fn input_write_reply(ictx: *mut input_ctx, data: *const u8, size: usize) {
    let allocation = ictx.cast::<InputContextAllocation>();
    if let Some(replies) = (*allocation).native.replies.borrow_mut().as_mut() {
        replies.extend_from_slice(::core::slice::from_raw_parts(data, size));
    } else if !(*ictx).wp.is_null() {
        // Replies go back to the pane PTY (upstream: bufferevent_write(ictx->event)).
        crate::mux::window::window_pane_write_raw((*ictx).wp, data.cast(), size);
    }
}

unsafe fn input_send_reply(ictx: *mut input_ctx, reply: &[u8]) {
    log_debug(
        b"%s: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_send_reply\0".as_ptr() as *const ::core::ffi::c_char,
        reply.len() as ::core::ffi::c_int,
        reply.as_ptr(),
    );
    input_write_reply(ictx, reply.as_ptr(), reply.len());
}

/// Sends the reply a queued request was holding, once the requests ahead of it
/// are done. Taking it keeps the request's own teardown from sending it twice.
unsafe fn input_send_queued_reply(ir: *mut input_request) {
    if let Some(reply) = (*ir).reply.take() {
        input_send_reply((*ir).ictx, reply.as_bytes());
    }
}

/// Answers the terminal with one complete escape sequence.
///
/// The reply exists in full before anything can happen to it, so a refused
/// allocation ends the process under `xvasprintf`'s diagnostic rather than
/// letting half a sequence reach the pane. With `add` the reply waits behind
/// the requests already outstanding instead of overtaking their answers.
unsafe fn input_reply(ictx: *mut input_ctx, add: bool, build: impl FnOnce(&mut ByteWriter)) {
    let reply = OpaqueCString::new(build_c_string_or_fatal(build));
    if add && !(*ictx).requests.tqh_first.is_null() {
        let ir = input_make_request(ictx, input_request_type::INPUT_REQUEST_QUEUE);
        (*ir).reply = Some(reply);
    } else {
        input_send_reply(ictx, reply.as_bytes());
    }
}
unsafe extern "C" fn input_clear(mut ictx: *mut input_ctx) {
    input_cancel_deadline(ictx, DeadlineKind::InputGround);
    *(&raw mut (*ictx).interm_buf as *mut u_char) = '\0' as u_char;
    (*ictx).interm_len = 0 as size_t;
    *(&raw mut (*ictx).param_buf as *mut u_char) = '\0' as u_char;
    (*ictx).param_len = 0 as size_t;
    *(*ictx).input_buf = '\0' as u_char;
    (*ictx).input_len = 0 as size_t;
    (*ictx).input_end = input_end_type::INPUT_END_ST;
    (*ictx).flags &= !INPUT_DISCARD;
}
unsafe extern "C" fn input_ground(mut ictx: *mut input_ctx) {
    input_cancel_deadline(ictx, DeadlineKind::InputGround);
    (*ictx.cast::<InputContextAllocation>())
        .native
        .since_ground
        .drain(usize::MAX);
    if (*ictx).input_space > INPUT_BUF_START as size_t {
        (*ictx).input_space = INPUT_BUF_START as size_t;
        (*ictx).input_buf = xrealloc(
            (*ictx).input_buf as *mut ::core::ffi::c_void,
            INPUT_BUF_START as size_t,
        ) as *mut u_char;
    }
}
unsafe extern "C" fn input_print(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut set: ::core::ffi::c_int = 0;
    input_stop_utf8(ictx);
    set = if (*ictx).cell.set == 0 as ::core::ffi::c_int {
        (*ictx).cell.g0set
    } else {
        (*ictx).cell.g1set
    };
    if set == 1 as ::core::ffi::c_int {
        (*ictx).cell.cell.attr =
            ((*ictx).cell.cell.attr as ::core::ffi::c_int | GRID_ATTR_CHARSET) as u_short;
    } else {
        (*ictx).cell.cell.attr =
            ((*ictx).cell.cell.attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
    }
    utf8_set(&raw mut (*ictx).cell.cell.data, (*ictx).ch as u_char);
    screen_write_collect_add(sctx, &raw mut (*ictx).cell.cell);
    utf8_copy(&raw mut (*ictx).last, &raw mut (*ictx).cell.cell.data);
    (*ictx).flags |= INPUT_LAST;
    (*ictx).cell.cell.attr =
        ((*ictx).cell.cell.attr as ::core::ffi::c_int & !GRID_ATTR_CHARSET) as u_short;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_intermediate(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    if (*ictx).interm_len == ::core::mem::size_of::<[u_char; 4]>().wrapping_sub(1usize) {
        (*ictx).flags |= INPUT_DISCARD;
    } else {
        let c2rust_fresh12 = (*ictx).interm_len;
        (*ictx).interm_len = (*ictx).interm_len.wrapping_add(1);
        (*ictx).interm_buf[c2rust_fresh12] = (*ictx).ch as u_char;
        (*ictx).interm_buf[(*ictx).interm_len] = '\0' as u_char;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_parameter(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    if (*ictx).param_len == ::core::mem::size_of::<[u_char; 64]>().wrapping_sub(1usize) {
        (*ictx).flags |= INPUT_DISCARD;
    } else {
        let c2rust_fresh11 = (*ictx).param_len;
        (*ictx).param_len = (*ictx).param_len.wrapping_add(1);
        (*ictx).param_buf[c2rust_fresh11] = (*ictx).ch as u_char;
        (*ictx).param_buf[(*ictx).param_len] = '\0' as u_char;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_input(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    let mut available: size_t = 0;
    available = (*ictx).input_space;
    while (*ictx).input_len.wrapping_add(1 as size_t) >= available {
        available = available.wrapping_mul(2 as size_t);
        if available > input_buffer_size {
            (*ictx).flags |= INPUT_DISCARD;
            return 0 as ::core::ffi::c_int;
        }
        (*ictx).input_buf =
            xrealloc((*ictx).input_buf as *mut ::core::ffi::c_void, available) as *mut u_char;
        (*ictx).input_space = available;
    }
    let c2rust_fresh0 = (*ictx).input_len;
    (*ictx).input_len = (*ictx).input_len.wrapping_add(1);
    *(*ictx).input_buf.offset(c2rust_fresh0 as isize) = (*ictx).ch as u_char;
    *(*ictx).input_buf.offset((*ictx).input_len as isize) = '\0' as u_char;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_c0_dispatch(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut wp: *mut window_pane = (*ictx).wp;
    let mut s: *mut screen = (*sctx).s;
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
    let mut first_gc: grid_cell = grid_cell {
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
    let mut cx: u_int = 0;
    let mut line: u_int = 0;
    let mut width: u_int = 0;
    let mut has_content: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    input_stop_utf8(ictx);
    log_debug(
        b"%s: '%c'\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_c0_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
        (*ictx).ch,
    );
    match (*ictx).ch {
        0 => {}
        7 => {
            if !wp.is_null() {
                events_fire_pane(b"pane-bell\0".as_ptr() as *const ::core::ffi::c_char, wp);
                alerts_queue((*wp).window, WINDOW_BELL);
            }
        }
        8 => {
            screen_write_backspace(sctx);
        }
        9 => {
            cx = (*s).cx;
            if cx < (*(*s).grid).sx.wrapping_sub(1 as u_int) {
                line = (*s).cy.wrapping_add((*(*s).grid).hsize);
                grid_get_cell((*s).grid, cx, line, &raw mut first_gc);
                loop {
                    if has_content == 0 {
                        grid_get_cell((*s).grid, cx, line, &raw mut gc);
                        if gc.data.size as ::core::ffi::c_int != 1 as ::core::ffi::c_int
                            || *(&raw mut gc.data.data as *mut u_char) as ::core::ffi::c_int
                                != ' ' as ::core::ffi::c_int
                            || grid_cells_look_equal(&raw mut gc, &raw mut first_gc) == 0
                        {
                            has_content = 1 as ::core::ffi::c_int;
                        }
                    }
                    cx = cx.wrapping_add(1);
                    if *(*s).tabs.offset((cx >> 3 as ::core::ffi::c_int) as isize)
                        as ::core::ffi::c_int
                        & (1 as ::core::ffi::c_int) << (cx & 0x7 as u_int)
                        != 0
                    {
                        break;
                    }
                    if cx >= (*(*s).grid).sx.wrapping_sub(1 as u_int) {
                        break;
                    }
                }
                width = cx.wrapping_sub((*s).cx);
                if has_content != 0 || width as usize > ::core::mem::size_of::<[u_char; 32]>() {
                    (*s).cx = cx;
                } else {
                    grid_get_cell((*s).grid, (*s).cx, line, &raw mut gc);
                    grid_set_tab(&raw mut gc, width);
                    screen_write_collect_add(sctx, &raw mut gc);
                }
            }
        }
        10 | 11 | 12 => {
            screen_write_linefeed(sctx, 0 as ::core::ffi::c_int, (*ictx).cell.cell.bg as u_int);
            if (*s).mode & MODE_CRLF != 0 {
                screen_write_carriagereturn(sctx);
            }
        }
        13 => {
            screen_write_carriagereturn(sctx);
        }
        14 => {
            (*ictx).cell.set = 1 as ::core::ffi::c_int;
        }
        15 => {
            (*ictx).cell.set = 0 as ::core::ffi::c_int;
        }
        _ => {
            log_debug(
                b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                b"input_c0_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
                (*ictx).ch,
            );
        }
    }
    (*ictx).flags &= !INPUT_LAST;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_esc_dispatch(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut s: *mut screen = (*sctx).s;
    let mut entry: *const input_table_entry = ::core::ptr::null::<input_table_entry>();
    if (*ictx).flags & INPUT_DISCARD != 0 {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: '%c', %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_esc_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
        (*ictx).ch,
        &raw mut (*ictx).interm_buf as *mut u_char,
    );
    entry = bsearch(
        ictx as *const ::core::ffi::c_void,
        &raw const input_esc_table as *const input_table_entry as *const ::core::ffi::c_void,
        ::core::mem::size_of::<[input_table_entry; 15]>()
            .wrapping_div(::core::mem::size_of::<input_table_entry>()),
        ::core::mem::size_of::<input_table_entry>(),
        Some(
            input_table_compare
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    ) as *const ::core::ffi::c_void as *const input_table_entry;
    if entry.is_null() {
        log_debug(
            b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
            b"input_esc_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
            (*ictx).ch,
        );
        return 0 as ::core::ffi::c_int;
    }
    match (*entry).r#type {
        9 => {
            colour_palette_clear((*ictx).palette);
            input_reset_cell(ictx);
            screen_write_reset(sctx);
            screen_write_fullredraw(sctx);
        }
        6 => {
            screen_write_linefeed(sctx, 0 as ::core::ffi::c_int, (*ictx).cell.cell.bg as u_int);
        }
        7 => {
            screen_write_carriagereturn(sctx);
            screen_write_linefeed(sctx, 0 as ::core::ffi::c_int, (*ictx).cell.cell.bg as u_int);
        }
        5 => {
            if (*s).cx < (*(*s).grid).sx {
                *(*s)
                    .tabs
                    .offset(((*s).cx >> 3 as ::core::ffi::c_int) as isize) = (*(*s)
                    .tabs
                    .offset(((*s).cx >> 3 as ::core::ffi::c_int) as isize)
                    as ::core::ffi::c_int
                    | (1 as ::core::ffi::c_int) << ((*s).cx & 0x7 as u_int))
                    as bitstr_t;
            }
        }
        8 => {
            screen_write_reverseindex(sctx, (*ictx).cell.cell.bg as u_int);
        }
        1 => {
            screen_write_mode_set(sctx, MODE_KKEYPAD);
        }
        2 => {
            screen_write_mode_clear(sctx, MODE_KKEYPAD);
        }
        4 => {
            input_save_state(ictx);
        }
        3 => {
            input_restore_state(ictx);
        }
        0 => {
            screen_write_alignmenttest(sctx);
        }
        11 => {
            (*ictx).cell.g0set = 1 as ::core::ffi::c_int;
        }
        10 => {
            (*ictx).cell.g0set = 0 as ::core::ffi::c_int;
        }
        13 => {
            (*ictx).cell.g1set = 1 as ::core::ffi::c_int;
        }
        12 => {
            (*ictx).cell.g1set = 0 as ::core::ffi::c_int;
        }
        14 | _ => {}
    }
    (*ictx).flags &= !INPUT_LAST;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_csi_dispatch(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut s: *mut screen = (*sctx).s;
    let mut entry: *const input_table_entry = ::core::ptr::null::<input_table_entry>();
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut i: ::core::ffi::c_int = 0;
    let mut n: ::core::ffi::c_int = 0;
    let mut m: ::core::ffi::c_int = 0;
    let mut ek: ::core::ffi::c_int = 0;
    let mut set: ::core::ffi::c_int = 0;
    let mut p: ::core::ffi::c_int = 0;
    let mut cx: u_int = 0;
    let mut bg: u_int = (*ictx).cell.cell.bg as u_int;
    if (*ictx).flags & INPUT_DISCARD != 0 {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: '%c' \"%s\" \"%s\"\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_csi_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
        (*ictx).ch,
        &raw mut (*ictx).interm_buf as *mut u_char,
        &raw mut (*ictx).param_buf as *mut u_char,
    );
    if input_split(ictx) != 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    entry = bsearch(
        ictx as *const ::core::ffi::c_void,
        &raw const input_csi_table as *const input_table_entry as *const ::core::ffi::c_void,
        ::core::mem::size_of::<[input_table_entry; 43]>()
            .wrapping_div(::core::mem::size_of::<input_table_entry>()),
        ::core::mem::size_of::<input_table_entry>(),
        Some(
            input_table_compare
                as unsafe extern "C" fn(
                    *const ::core::ffi::c_void,
                    *const ::core::ffi::c_void,
                ) -> ::core::ffi::c_int,
        ),
    ) as *const ::core::ffi::c_void as *const input_table_entry;
    if entry.is_null() {
        log_debug(
            b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
            b"input_csi_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
            (*ictx).ch,
        );
        return 0 as ::core::ffi::c_int;
    }
    match (*entry).r#type {
        0 => {
            cx = (*s).cx;
            if cx > (*(*s).grid).sx.wrapping_sub(1 as u_int) {
                cx = (*(*s).grid).sx.wrapping_sub(1 as u_int);
            }
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                while cx > 0 as u_int && {
                    let c2rust_fresh9 = n;
                    n -= 1;
                    c2rust_fresh9 > 0 as ::core::ffi::c_int
                } {
                    loop {
                        cx = cx.wrapping_sub(1);
                        if !(cx > 0 as u_int
                            && *(*s).tabs.offset((cx >> 3 as ::core::ffi::c_int) as isize)
                                as ::core::ffi::c_int
                                & (1 as ::core::ffi::c_int) << (cx & 0x7 as u_int)
                                == 0)
                        {
                            break;
                        }
                    }
                }
                (*s).cx = cx;
            }
        }
        3 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_cursorleft(sctx, n as u_int);
            }
        }
        4 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_cursordown(sctx, n as u_int);
            }
        }
        5 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_cursorright(sctx, n as u_int);
            }
        }
        6 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            m = input_get(
                ictx,
                1 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int && m != -1 as ::core::ffi::c_int {
                screen_write_cursormove(
                    sctx,
                    m - 1 as ::core::ffi::c_int,
                    n - 1 as ::core::ffi::c_int,
                    1 as ::core::ffi::c_int,
                );
            }
        }
        23 => {
            n = input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            if n == 4 as ::core::ffi::c_int {
                m = input_get(
                    ictx,
                    1 as u_int,
                    0 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                );
                ek = options_get_number(
                    global_options,
                    b"extended-keys\0".as_ptr() as *const ::core::ffi::c_char,
                ) as ::core::ffi::c_int;
                if ek != 0 as ::core::ffi::c_int {
                    screen_write_mode_clear(sctx, EXTENDED_KEY_MODES);
                    if m == 2 as ::core::ffi::c_int {
                        screen_write_mode_set(sctx, MODE_KEYS_EXTENDED_2);
                    } else if m == 1 as ::core::ffi::c_int || ek == 2 as ::core::ffi::c_int {
                        screen_write_mode_set(sctx, MODE_KEYS_EXTENDED);
                    }
                }
            }
        }
        22 => {
            n = input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            if n == 4 as ::core::ffi::c_int {
                screen_write_mode_clear(sctx, MODE_KEYS_EXTENDED | MODE_KEYS_EXTENDED_2);
                if options_get_number(
                    global_options,
                    b"extended-keys\0".as_ptr() as *const ::core::ffi::c_char,
                ) == 2 as ::core::ffi::c_longlong
                {
                    screen_write_mode_set(sctx, MODE_KEYS_EXTENDED);
                }
            }
        }
        39 => {
            input_csi_dispatch_winops(ictx);
        }
        7 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_cursorup(sctx, n as u_int);
            }
        }
        1 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_carriagereturn(sctx);
                screen_write_cursordown(sctx, n as u_int);
            }
        }
        2 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_carriagereturn(sctx);
                screen_write_cursorup(sctx, n as u_int);
            }
        }
        8 => {
            match input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            ) {
                -1 => {}
                0 => {
                    input_reply(ictx, true, |reply| reply.bytes(b"\x1B[?1;2c"));
                }
                _ => {
                    log_debug(
                        b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                        b"input_csi_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
                        (*ictx).ch,
                    );
                }
            }
        }
        9 => {
            match input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            ) {
                -1 => {}
                0 => {
                    input_reply(ictx, true, |reply| reply.bytes(b"\x1B[>84;0;0c"));
                }
                _ => {
                    log_debug(
                        b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                        b"input_csi_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
                        (*ictx).ch,
                    );
                }
            }
        }
        16 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_clearcharacter(sctx, n as u_int, bg);
            }
        }
        10 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_deletecharacter(sctx, n as u_int, bg);
            }
        }
        12 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            m = input_get(
                ictx,
                1 as u_int,
                1 as ::core::ffi::c_int,
                (*(*s).grid).sy as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int && m != -1 as ::core::ffi::c_int {
                screen_write_scrollregion(
                    sctx,
                    (n - 1 as ::core::ffi::c_int) as u_int,
                    (m - 1 as ::core::ffi::c_int) as u_int,
                );
            }
        }
        13 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_deleteline(sctx, n as u_int, bg);
            }
        }
        15 => {
            match input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            ) {
                996 => {
                    input_report_current_theme(ictx);
                }
                _ => {}
            }
        }
        24 => {
            m = input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            match m {
                4 => {
                    n = if (*s).mode & MODE_INSERT != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                _ => {
                    n = 0 as ::core::ffi::c_int;
                }
            }
            if m > 0 as ::core::ffi::c_int {
                input_reply(ictx, true, |reply| write!(reply, "\x1B[{m};{n}$y"));
            }
        }
        25 => {
            m = input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            match m {
                1 => {
                    n = if (*s).mode & MODE_KCURSOR != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                3 => {
                    n = 4 as ::core::ffi::c_int;
                }
                6 => {
                    n = if (*s).mode & MODE_ORIGIN != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                7 => {
                    n = if (*s).mode & MODE_WRAP != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                12 => {
                    if (*s).cstyle.0 != screen_cursor_style::SCREEN_CURSOR_DEFAULT.0
                        || (*s).mode & MODE_CURSOR_BLINKING_SET != 0
                    {
                        n = if (*s).mode & MODE_CURSOR_BLINKING != 0 {
                            1 as ::core::ffi::c_int
                        } else {
                            2 as ::core::ffi::c_int
                        };
                    } else {
                        if !(*ictx).wp.is_null() {
                            oo = (*(*ictx).wp).options;
                        } else {
                            oo = global_w_options;
                        }
                        p = options_get_number(
                            oo,
                            b"cursor-style\0".as_ptr() as *const ::core::ffi::c_char,
                        ) as ::core::ffi::c_int;
                        n = if p == 1 as ::core::ffi::c_int
                            || p == 3 as ::core::ffi::c_int
                            || p == 5 as ::core::ffi::c_int
                        {
                            1 as ::core::ffi::c_int
                        } else {
                            2 as ::core::ffi::c_int
                        };
                    }
                }
                25 => {
                    n = if (*s).mode & MODE_CURSOR != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                47 | 1047 | 1049 => {
                    n = if !(*s).saved_grid.is_null() {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                1000 => {
                    n = if (*s).mode & MODE_MOUSE_STANDARD != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                1002 => {
                    n = if (*s).mode & MODE_MOUSE_BUTTON != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                1003 => {
                    n = if (*s).mode & MODE_MOUSE_ALL != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                1004 => {
                    n = if (*s).mode & MODE_FOCUSON != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                1005 => {
                    n = if (*s).mode & MODE_MOUSE_UTF8 != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                1006 => {
                    n = if (*s).mode & MODE_MOUSE_SGR != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                2004 => {
                    n = if (*s).mode & MODE_BRACKETPASTE != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                2026 => {
                    n = if (*s).mode & MODE_SYNC != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                2031 => {
                    n = if (*s).mode & MODE_THEME_UPDATES != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                _ => {
                    n = 0 as ::core::ffi::c_int;
                }
            }
            if m > 0 as ::core::ffi::c_int {
                input_reply(ictx, true, |reply| write!(reply, "\x1B[?{m};{n}$y"));
            }
        }
        14 => {
            match input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            ) {
                -1 => {}
                5 => {
                    input_reply(ictx, true, |reply| reply.bytes(b"\x1B[0n"));
                }
                6 => {
                    let (row, column) = (
                        (*s).cy.wrapping_add(1 as u_int),
                        (*s).cx.wrapping_add(1 as u_int),
                    );
                    input_reply(ictx, true, |reply| write!(reply, "\x1B[{row};{column}R"));
                }
                _ => {
                    log_debug(
                        b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                        b"input_csi_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
                        (*ictx).ch,
                    );
                }
            }
        }
        17 => {
            match input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            ) {
                -1 => {}
                0 => {
                    screen_write_clearendofscreen(sctx, bg);
                }
                1 => {
                    screen_write_clearstartofscreen(sctx, bg);
                }
                2 => {
                    screen_write_clearscreen(sctx, bg);
                }
                3 => {
                    if input_get(
                        ictx,
                        1 as u_int,
                        0 as ::core::ffi::c_int,
                        0 as ::core::ffi::c_int,
                    ) == 0 as ::core::ffi::c_int
                    {
                        screen_write_clearhistory(sctx);
                    }
                }
                _ => {
                    log_debug(
                        b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                        b"input_csi_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
                        (*ictx).ch,
                    );
                }
            }
        }
        18 => {
            match input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            ) {
                -1 => {}
                0 => {
                    screen_write_clearendofline(sctx, bg);
                }
                1 => {
                    screen_write_clearstartofline(sctx, bg);
                }
                2 => {
                    screen_write_clearline(sctx, bg);
                }
                _ => {
                    log_debug(
                        b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                        b"input_csi_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
                        (*ictx).ch,
                    );
                }
            }
        }
        19 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_cursormove(
                    sctx,
                    n - 1 as ::core::ffi::c_int,
                    -1 as ::core::ffi::c_int,
                    1 as ::core::ffi::c_int,
                );
            }
        }
        20 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_insertcharacter(sctx, n as u_int, bg);
            }
        }
        21 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_insertline(sctx, n as u_int, bg);
            }
        }
        27 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                m = (*(*s).grid).sx.wrapping_sub((*s).cx) as ::core::ffi::c_int;
                if n > m {
                    n = m;
                }
                if !(*ictx).flags & INPUT_LAST == 0 {
                    set = if (*ictx).cell.set == 0 as ::core::ffi::c_int {
                        (*ictx).cell.g0set
                    } else {
                        (*ictx).cell.g1set
                    };
                    if set == 1 as ::core::ffi::c_int {
                        (*ictx).cell.cell.attr = ((*ictx).cell.cell.attr as ::core::ffi::c_int
                            | GRID_ATTR_CHARSET)
                            as u_short;
                    } else {
                        (*ictx).cell.cell.attr = ((*ictx).cell.cell.attr as ::core::ffi::c_int
                            & !GRID_ATTR_CHARSET)
                            as u_short;
                    }
                    utf8_copy(&raw mut (*ictx).cell.cell.data, &raw mut (*ictx).last);
                    i = 0 as ::core::ffi::c_int;
                    while i < n {
                        screen_write_collect_add(sctx, &raw mut (*ictx).cell.cell);
                        i += 1;
                    }
                }
            }
        }
        26 => {
            input_restore_state(ictx);
        }
        28 => {
            input_csi_dispatch_rm(ictx);
        }
        29 => {
            input_csi_dispatch_rm_private(ictx);
        }
        30 => {
            input_save_state(ictx);
        }
        32 => {
            input_csi_dispatch_sgr(ictx);
        }
        33 => {
            input_csi_dispatch_sm(ictx);
        }
        35 => {
            input_csi_dispatch_sm_private(ictx);
        }
        34 => {
            input_csi_dispatch_sm_graphics(ictx);
        }
        36 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_scrollup(sctx, n as u_int, bg);
            }
        }
        31 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_scrolldown(sctx, n as u_int, bg);
            }
        }
        37 => {
            match input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            ) {
                -1 => {}
                0 => {
                    if (*s).cx < (*(*s).grid).sx {
                        *(*s)
                            .tabs
                            .offset(((*s).cx >> 3 as ::core::ffi::c_int) as isize) = (*(*s)
                            .tabs
                            .offset(((*s).cx >> 3 as ::core::ffi::c_int) as isize)
                            as ::core::ffi::c_int
                            & !((1 as ::core::ffi::c_int) << ((*s).cx & 0x7 as u_int)))
                            as bitstr_t;
                    }
                }
                3 => {
                    let mut _name: *mut bitstr_t = (*s).tabs;
                    let mut _start: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
                    let mut _stop: ::core::ffi::c_int =
                        (*(*s).grid).sx.wrapping_sub(1 as u_int) as ::core::ffi::c_int;
                    while _start <= _stop {
                        *_name.offset((_start >> 3 as ::core::ffi::c_int) as isize) = (*_name
                            .offset((_start >> 3 as ::core::ffi::c_int) as isize)
                            as ::core::ffi::c_int
                            & !((1 as ::core::ffi::c_int) << (_start & 0x7 as ::core::ffi::c_int)))
                            as bitstr_t;
                        _start += 1;
                    }
                }
                _ => {
                    log_debug(
                        b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                        b"input_csi_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
                        (*ictx).ch,
                    );
                }
            }
        }
        38 => {
            n = input_get(
                ictx,
                0 as u_int,
                1 as ::core::ffi::c_int,
                1 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_write_cursormove(
                    sctx,
                    -1 as ::core::ffi::c_int,
                    n - 1 as ::core::ffi::c_int,
                    1 as ::core::ffi::c_int,
                );
            }
        }
        11 => {
            n = input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            if n != -1 as ::core::ffi::c_int {
                screen_set_cursor_style(n as u_int, &raw mut (*s).cstyle, &raw mut (*s).mode);
                if n == 0 as ::core::ffi::c_int {
                    screen_write_mode_clear(sctx, MODE_CURSOR_BLINKING_SET);
                }
            }
        }
        40 => {
            n = input_get(
                ictx,
                0 as u_int,
                0 as ::core::ffi::c_int,
                0 as ::core::ffi::c_int,
            );
            if n == 0 as ::core::ffi::c_int {
                input_reply(ictx, true, |reply| {
                    reply.bytes(b"\x1BP>|tmux ");
                    reply.c_str(getversion());
                    reply.bytes(b"\x1B\\");
                });
            }
        }
        _ => {}
    }
    (*ictx).flags &= !INPUT_LAST;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_csi_dispatch_rm(mut ictx: *mut input_ctx) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < (*ictx).param_list_len {
        match input_get(ictx, i, 0 as ::core::ffi::c_int, -1 as ::core::ffi::c_int) {
            -1 => {}
            4 => {
                screen_write_mode_clear(sctx, MODE_INSERT);
            }
            34 => {
                screen_write_mode_set(sctx, MODE_CURSOR_VERY_VISIBLE);
            }
            _ => {
                log_debug(
                    b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                    b"input_csi_dispatch_rm\0".as_ptr() as *const ::core::ffi::c_char,
                    (*ictx).ch,
                );
            }
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn input_csi_dispatch_rm_private(mut ictx: *mut input_ctx) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut gc: *mut grid_cell = &raw mut (*ictx).cell.cell;
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < (*ictx).param_list_len {
        match input_get(ictx, i, 0 as ::core::ffi::c_int, -1 as ::core::ffi::c_int) {
            -1 => {}
            1 => {
                screen_write_mode_clear(sctx, MODE_KCURSOR);
            }
            3 => {
                screen_write_cursormove(
                    sctx,
                    0 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    1 as ::core::ffi::c_int,
                );
                screen_write_clearscreen(sctx, (*gc).bg as u_int);
            }
            6 => {
                screen_write_mode_clear(sctx, MODE_ORIGIN);
                screen_write_cursormove(
                    sctx,
                    0 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    1 as ::core::ffi::c_int,
                );
            }
            7 => {
                screen_write_mode_clear(sctx, MODE_WRAP);
            }
            12 => {
                screen_write_mode_clear(sctx, MODE_CURSOR_BLINKING);
                screen_write_mode_set(sctx, MODE_CURSOR_BLINKING_SET);
            }
            25 => {
                screen_write_mode_clear(sctx, MODE_CURSOR);
            }
            1000 | 1001 | 1002 | 1003 => {
                screen_write_mode_clear(sctx, ALL_MOUSE_MODES);
            }
            1004 => {
                screen_write_mode_clear(sctx, MODE_FOCUSON);
            }
            1005 => {
                screen_write_mode_clear(sctx, MODE_MOUSE_UTF8);
            }
            1006 => {
                screen_write_mode_clear(sctx, MODE_MOUSE_SGR);
            }
            47 | 1047 => {
                screen_write_alternateoff(sctx, gc, 0 as ::core::ffi::c_int);
            }
            1049 => {
                screen_write_alternateoff(sctx, gc, 1 as ::core::ffi::c_int);
            }
            2004 => {
                screen_write_mode_clear(sctx, MODE_BRACKETPASTE);
            }
            2026 => {
                screen_write_end_sync(sctx);
            }
            2031 => {
                screen_write_mode_clear(sctx, MODE_THEME_UPDATES);
                if !(*ictx).wp.is_null() {
                    (*(*ictx).wp).flags &= !PANE_THEMECHANGED;
                }
            }
            _ => {
                log_debug(
                    b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                    b"input_csi_dispatch_rm_private\0".as_ptr() as *const ::core::ffi::c_char,
                    (*ictx).ch,
                );
            }
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn input_csi_dispatch_sm(mut ictx: *mut input_ctx) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < (*ictx).param_list_len {
        match input_get(ictx, i, 0 as ::core::ffi::c_int, -1 as ::core::ffi::c_int) {
            -1 => {}
            4 => {
                screen_write_mode_set(sctx, MODE_INSERT);
            }
            34 => {
                screen_write_mode_clear(sctx, MODE_CURSOR_VERY_VISIBLE);
            }
            _ => {
                log_debug(
                    b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                    b"input_csi_dispatch_sm\0".as_ptr() as *const ::core::ffi::c_char,
                    (*ictx).ch,
                );
            }
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn input_csi_dispatch_sm_private(mut ictx: *mut input_ctx) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut gc: *mut grid_cell = &raw mut (*ictx).cell.cell;
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < (*ictx).param_list_len {
        match input_get(ictx, i, 0 as ::core::ffi::c_int, -1 as ::core::ffi::c_int) {
            -1 => {}
            1 => {
                screen_write_mode_set(sctx, MODE_KCURSOR);
            }
            3 => {
                screen_write_cursormove(
                    sctx,
                    0 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    1 as ::core::ffi::c_int,
                );
                screen_write_clearscreen(sctx, (*ictx).cell.cell.bg as u_int);
            }
            6 => {
                screen_write_mode_set(sctx, MODE_ORIGIN);
                screen_write_cursormove(
                    sctx,
                    0 as ::core::ffi::c_int,
                    0 as ::core::ffi::c_int,
                    1 as ::core::ffi::c_int,
                );
            }
            7 => {
                screen_write_mode_set(sctx, MODE_WRAP);
            }
            12 => {
                screen_write_mode_set(sctx, MODE_CURSOR_BLINKING);
                screen_write_mode_set(sctx, MODE_CURSOR_BLINKING_SET);
            }
            25 => {
                screen_write_mode_set(sctx, MODE_CURSOR);
            }
            1000 => {
                screen_write_mode_clear(sctx, ALL_MOUSE_MODES);
                screen_write_mode_set(sctx, MODE_MOUSE_STANDARD);
            }
            1002 => {
                screen_write_mode_clear(sctx, ALL_MOUSE_MODES);
                screen_write_mode_set(sctx, MODE_MOUSE_BUTTON);
            }
            1003 => {
                screen_write_mode_clear(sctx, ALL_MOUSE_MODES);
                screen_write_mode_set(sctx, MODE_MOUSE_ALL);
            }
            1004 => {
                screen_write_mode_set(sctx, MODE_FOCUSON);
            }
            1005 => {
                screen_write_mode_set(sctx, MODE_MOUSE_UTF8);
            }
            1006 => {
                screen_write_mode_set(sctx, MODE_MOUSE_SGR);
            }
            47 | 1047 => {
                screen_write_alternateon(sctx, gc, 0 as ::core::ffi::c_int);
            }
            1049 => {
                screen_write_alternateon(sctx, gc, 1 as ::core::ffi::c_int);
            }
            2004 => {
                screen_write_mode_set(sctx, MODE_BRACKETPASTE);
            }
            2031 => {
                screen_write_mode_set(sctx, MODE_THEME_UPDATES);
                if !(*ictx).wp.is_null() {
                    (*(*ictx).wp).last_theme = window_pane_get_theme((*ictx).wp);
                    (*(*ictx).wp).flags &= !PANE_THEMECHANGED;
                }
            }
            2026 => {
                screen_write_start_sync((*ictx).wp);
            }
            _ => {
                log_debug(
                    b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                    b"input_csi_dispatch_sm_private\0".as_ptr() as *const ::core::ffi::c_char,
                    (*ictx).ch,
                );
            }
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn input_csi_dispatch_sm_graphics(_ictx: *mut input_ctx) {}
unsafe extern "C" fn input_csi_dispatch_winops(mut ictx: *mut input_ctx) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut s: *mut screen = (*sctx).s;
    let mut wp: *mut window_pane = (*ictx).wp;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut x: u_int = (*(*s).grid).sx;
    let mut y: u_int = (*(*s).grid).sy;
    let mut n: ::core::ffi::c_int = 0;
    let mut m: ::core::ffi::c_int = 0;
    if !wp.is_null() {
        w = (*wp).window as *mut window;
    }
    m = 0 as ::core::ffi::c_int;
    loop {
        n = input_get(
            ictx,
            m as u_int,
            0 as ::core::ffi::c_int,
            -1 as ::core::ffi::c_int,
        );
        if n == -1 as ::core::ffi::c_int {
            break;
        }
        's_198: {
            match n {
                1 | 2 | 5 | 6 | 7 | 11 | 13 | 20 | 21 | 24 => {
                    break 's_198;
                }
                3 | 4 | 8 => {
                    m += 1;
                    if input_get(
                        ictx,
                        m as u_int,
                        0 as ::core::ffi::c_int,
                        -1 as ::core::ffi::c_int,
                    ) == -1 as ::core::ffi::c_int
                    {
                        return;
                    }
                }
                9 | 10 => {}
                14 => {
                    if w.is_null() {
                        break 's_198;
                    } else {
                        let (height, width) =
                            (y.wrapping_mul((*w).ypixel), x.wrapping_mul((*w).xpixel));
                        input_reply(ictx, true, |reply| {
                            write!(reply, "\x1B[4;{height};{width}t")
                        });
                        break 's_198;
                    }
                }
                15 => {
                    if w.is_null() {
                        break 's_198;
                    } else {
                        let (height, width) =
                            (y.wrapping_mul((*w).ypixel), x.wrapping_mul((*w).xpixel));
                        input_reply(ictx, true, |reply| {
                            write!(reply, "\x1B[5;{height};{width}t")
                        });
                        break 's_198;
                    }
                }
                16 => {
                    if w.is_null() {
                        break 's_198;
                    } else {
                        let (ypixel, xpixel) = ((*w).ypixel, (*w).xpixel);
                        input_reply(ictx, true, |reply| {
                            write!(reply, "\x1B[6;{ypixel};{xpixel}t")
                        });
                        break 's_198;
                    }
                }
                18 => {
                    input_reply(ictx, true, |reply| write!(reply, "\x1B[8;{y};{x}t"));
                    break 's_198;
                }
                19 => {
                    input_reply(ictx, true, |reply| write!(reply, "\x1B[9;{y};{x}t"));
                    break 's_198;
                }
                22 => {
                    m += 1;
                    match input_get(
                        ictx,
                        m as u_int,
                        0 as ::core::ffi::c_int,
                        -1 as ::core::ffi::c_int,
                    ) {
                        -1 => return,
                        0 | 2 => {
                            screen_push_title((*sctx).s);
                        }
                        _ => {}
                    }
                    break 's_198;
                }
                23 => {
                    m += 1;
                    match input_get(
                        ictx,
                        m as u_int,
                        0 as ::core::ffi::c_int,
                        -1 as ::core::ffi::c_int,
                    ) {
                        -1 => return,
                        0 | 2 => {
                            screen_pop_title((*sctx).s);
                            if !wp.is_null() {
                                input_fire_pane_title_changed(wp, (*(*sctx).s).title);
                                server_redraw_window_borders(w);
                                server_status_window(w);
                            }
                        }
                        _ => {}
                    }
                    break 's_198;
                }
                _ => {
                    log_debug(
                        b"%s: unknown '%c'\0".as_ptr() as *const ::core::ffi::c_char,
                        b"input_csi_dispatch_winops\0".as_ptr() as *const ::core::ffi::c_char,
                        (*ictx).ch,
                    );
                    break 's_198;
                }
            }
            m += 1;
            if input_get(
                ictx,
                m as u_int,
                0 as ::core::ffi::c_int,
                -1 as ::core::ffi::c_int,
            ) == -1 as ::core::ffi::c_int
            {
                return;
            }
        }
        m += 1;
    }
}
unsafe extern "C" fn input_csi_dispatch_sgr_256_do(
    mut ictx: *mut input_ctx,
    mut fgbg: ::core::ffi::c_int,
    mut c: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut gc: *mut grid_cell = &raw mut (*ictx).cell.cell;
    if c == -1 as ::core::ffi::c_int || c > 255 as ::core::ffi::c_int {
        if fgbg == 38 as ::core::ffi::c_int {
            (*gc).fg = 8 as ::core::ffi::c_int;
        } else if fgbg == 48 as ::core::ffi::c_int {
            (*gc).bg = 8 as ::core::ffi::c_int;
        }
    } else if fgbg == 38 as ::core::ffi::c_int {
        (*gc).fg = c | COLOUR_FLAG_256;
    } else if fgbg == 48 as ::core::ffi::c_int {
        (*gc).bg = c | COLOUR_FLAG_256;
    } else if fgbg == 58 as ::core::ffi::c_int {
        (*gc).us = c | COLOUR_FLAG_256;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_csi_dispatch_sgr_256(
    mut ictx: *mut input_ctx,
    mut fgbg: ::core::ffi::c_int,
    mut i: *mut u_int,
) {
    let mut c: ::core::ffi::c_int = 0;
    c = input_get(
        ictx,
        (*i).wrapping_add(1 as u_int),
        0 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    );
    if input_csi_dispatch_sgr_256_do(ictx, fgbg, c) != 0 {
        *i = (*i).wrapping_add(1);
    }
}
unsafe extern "C" fn input_csi_dispatch_sgr_rgb_do(
    mut ictx: *mut input_ctx,
    mut fgbg: ::core::ffi::c_int,
    mut r: ::core::ffi::c_int,
    mut g: ::core::ffi::c_int,
    mut b: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut gc: *mut grid_cell = &raw mut (*ictx).cell.cell;
    if r == -1 as ::core::ffi::c_int || r > 255 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if g == -1 as ::core::ffi::c_int || g > 255 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if b == -1 as ::core::ffi::c_int || b > 255 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if fgbg == 38 as ::core::ffi::c_int {
        (*gc).fg = colour_join_rgb(r as u_char, g as u_char, b as u_char);
    } else if fgbg == 48 as ::core::ffi::c_int {
        (*gc).bg = colour_join_rgb(r as u_char, g as u_char, b as u_char);
    } else if fgbg == 58 as ::core::ffi::c_int {
        (*gc).us = colour_join_rgb(r as u_char, g as u_char, b as u_char);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_csi_dispatch_sgr_rgb(
    mut ictx: *mut input_ctx,
    mut fgbg: ::core::ffi::c_int,
    mut i: *mut u_int,
) {
    let mut r: ::core::ffi::c_int = 0;
    let mut g: ::core::ffi::c_int = 0;
    let mut b: ::core::ffi::c_int = 0;
    r = input_get(
        ictx,
        (*i).wrapping_add(1 as u_int),
        0 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    );
    g = input_get(
        ictx,
        (*i).wrapping_add(2 as u_int),
        0 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    );
    b = input_get(
        ictx,
        (*i).wrapping_add(3 as u_int),
        0 as ::core::ffi::c_int,
        -1 as ::core::ffi::c_int,
    );
    if input_csi_dispatch_sgr_rgb_do(ictx, fgbg, r, g, b) != 0 {
        *i = (*i).wrapping_add(3 as u_int);
    }
}
unsafe extern "C" fn input_csi_dispatch_sgr_colon(mut ictx: *mut input_ctx, mut i: u_int) {
    let mut gc: *mut grid_cell = &raw mut (*ictx).cell.cell;
    let mut s: *mut ::core::ffi::c_char = (*ictx).param_list[i as usize].c2rust_unnamed.str;
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ptr: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut p: [::core::ffi::c_int; 8] = [0; 8];
    let mut n: u_int = 0;
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    n = 0 as u_int;
    while (n as usize)
        < ::core::mem::size_of::<[::core::ffi::c_int; 8]>()
            .wrapping_div(::core::mem::size_of::<::core::ffi::c_int>())
    {
        p[n as usize] = -1 as ::core::ffi::c_int;
        n = n.wrapping_add(1);
    }
    n = 0 as u_int;
    copy = xstrdup(s);
    ptr = copy;
    loop {
        out = strsep(&raw mut ptr, b":\0".as_ptr() as *const ::core::ffi::c_char);
        if out.is_null() {
            break;
        }
        if *out as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            let c2rust_fresh10 = n;
            n = n.wrapping_add(1);
            p[c2rust_fresh10 as usize] = strtonum(
                out,
                0 as ::core::ffi::c_longlong,
                INT_MAX as ::core::ffi::c_longlong,
                &raw mut errstr,
            ) as ::core::ffi::c_int;
            if !errstr.is_null()
                || n as usize
                    == ::core::mem::size_of::<[::core::ffi::c_int; 8]>()
                        .wrapping_div(::core::mem::size_of::<::core::ffi::c_int>())
            {
                free(copy as *mut ::core::ffi::c_void);
                return;
            }
        } else {
            n = n.wrapping_add(1);
            if n as usize
                == ::core::mem::size_of::<[::core::ffi::c_int; 8]>()
                    .wrapping_div(::core::mem::size_of::<::core::ffi::c_int>())
            {
                free(copy as *mut ::core::ffi::c_void);
                return;
            }
        }
        log_debug(
            b"%s: %u = %d\0".as_ptr() as *const ::core::ffi::c_char,
            b"input_csi_dispatch_sgr_colon\0".as_ptr() as *const ::core::ffi::c_char,
            n.wrapping_sub(1 as u_int),
            p[n.wrapping_sub(1 as u_int) as usize],
        );
    }
    free(copy as *mut ::core::ffi::c_void);
    if n == 0 as u_int {
        return;
    }
    if p[0usize] == 4 as ::core::ffi::c_int {
        if n != 2 as u_int {
            return;
        }
        match p[1usize] {
            0 => {
                (*gc).attr =
                    ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_ALL_UNDERSCORE) as u_short;
            }
            1 => {
                (*gc).attr =
                    ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_ALL_UNDERSCORE) as u_short;
                (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_UNDERSCORE) as u_short;
            }
            2 => {
                (*gc).attr =
                    ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_ALL_UNDERSCORE) as u_short;
                (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_UNDERSCORE_2) as u_short;
            }
            3 => {
                (*gc).attr =
                    ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_ALL_UNDERSCORE) as u_short;
                (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_UNDERSCORE_3) as u_short;
            }
            4 => {
                (*gc).attr =
                    ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_ALL_UNDERSCORE) as u_short;
                (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_UNDERSCORE_4) as u_short;
            }
            5 => {
                (*gc).attr =
                    ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_ALL_UNDERSCORE) as u_short;
                (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_UNDERSCORE_5) as u_short;
            }
            _ => {}
        }
        return;
    }
    if n < 2 as u_int
        || p[0usize] != 38 as ::core::ffi::c_int
            && p[0usize] != 48 as ::core::ffi::c_int
            && p[0usize] != 58 as ::core::ffi::c_int
    {
        return;
    }
    match p[1usize] {
        2 => {
            if n >= 3 as u_int {
                if n == 5 as u_int {
                    i = 2 as u_int;
                } else {
                    i = 3 as u_int;
                }
                if n >= i.wrapping_add(3 as u_int) {
                    input_csi_dispatch_sgr_rgb_do(
                        ictx,
                        p[0usize],
                        p[i as usize],
                        p[i.wrapping_add(1 as u_int) as usize],
                        p[i.wrapping_add(2 as u_int) as usize],
                    );
                }
            }
        }
        5 => {
            if n >= 3 as u_int {
                input_csi_dispatch_sgr_256_do(ictx, p[0usize], p[2usize]);
            }
        }
        _ => {}
    };
}
unsafe extern "C" fn input_csi_dispatch_sgr(mut ictx: *mut input_ctx) {
    let mut gc: *mut grid_cell = &raw mut (*ictx).cell.cell;
    let mut i: u_int = 0;
    let mut link: u_int = 0;
    let mut n: ::core::ffi::c_int = 0;
    if (*ictx).param_list_len == 0 as u_int {
        memcpy(
            gc as *mut ::core::ffi::c_void,
            &raw const grid_default_cell as *const ::core::ffi::c_void,
            ::core::mem::size_of::<grid_cell>(),
        );
        return;
    }
    i = 0 as u_int;
    while i < (*ictx).param_list_len {
        if (*ictx).param_list[i as usize].r#type.0 == C2Rust_Unnamed_33::INPUT_STRING.0 {
            input_csi_dispatch_sgr_colon(ictx, i);
        } else {
            n = input_get(ictx, i, 0 as ::core::ffi::c_int, 0 as ::core::ffi::c_int);
            if n != -1 as ::core::ffi::c_int {
                if n == 38 as ::core::ffi::c_int
                    || n == 48 as ::core::ffi::c_int
                    || n == 58 as ::core::ffi::c_int
                {
                    i = i.wrapping_add(1);
                    match input_get(ictx, i, 0 as ::core::ffi::c_int, -1 as ::core::ffi::c_int) {
                        2 => {
                            input_csi_dispatch_sgr_rgb(ictx, n, &raw mut i);
                        }
                        5 => {
                            input_csi_dispatch_sgr_256(ictx, n, &raw mut i);
                        }
                        _ => {}
                    }
                } else {
                    match n {
                        0 => {
                            link = (*gc).link;
                            memcpy(
                                gc as *mut ::core::ffi::c_void,
                                &raw const grid_default_cell as *const ::core::ffi::c_void,
                                ::core::mem::size_of::<grid_cell>(),
                            );
                            (*gc).link = link;
                        }
                        1 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_BRIGHT) as u_short;
                        }
                        2 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_DIM) as u_short;
                        }
                        3 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_ITALICS) as u_short;
                        }
                        4 => {
                            (*gc).attr = ((*gc).attr as ::core::ffi::c_int
                                & !GRID_ATTR_ALL_UNDERSCORE)
                                as u_short;
                            (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_UNDERSCORE)
                                as u_short;
                        }
                        5 | 6 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_BLINK) as u_short;
                        }
                        7 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_REVERSE) as u_short;
                        }
                        8 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_HIDDEN) as u_short;
                        }
                        9 => {
                            (*gc).attr = ((*gc).attr as ::core::ffi::c_int
                                | GRID_ATTR_STRIKETHROUGH)
                                as u_short;
                        }
                        21 => {
                            (*gc).attr = ((*gc).attr as ::core::ffi::c_int
                                & !GRID_ATTR_ALL_UNDERSCORE)
                                as u_short;
                            (*gc).attr = ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_UNDERSCORE_2)
                                as u_short;
                        }
                        22 => {
                            (*gc).attr = ((*gc).attr as ::core::ffi::c_int
                                & !(GRID_ATTR_BRIGHT | GRID_ATTR_DIM))
                                as u_short;
                        }
                        23 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_ITALICS) as u_short;
                        }
                        24 => {
                            (*gc).attr = ((*gc).attr as ::core::ffi::c_int
                                & !GRID_ATTR_ALL_UNDERSCORE)
                                as u_short;
                        }
                        25 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_BLINK) as u_short;
                        }
                        27 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_REVERSE) as u_short;
                        }
                        28 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_HIDDEN) as u_short;
                        }
                        29 => {
                            (*gc).attr = ((*gc).attr as ::core::ffi::c_int
                                & !GRID_ATTR_STRIKETHROUGH)
                                as u_short;
                        }
                        30 | 31 | 32 | 33 | 34 | 35 | 36 | 37 => {
                            (*gc).fg = n - 30 as ::core::ffi::c_int;
                        }
                        39 => {
                            (*gc).fg = 8 as ::core::ffi::c_int;
                        }
                        40 | 41 | 42 | 43 | 44 | 45 | 46 | 47 => {
                            (*gc).bg = n - 40 as ::core::ffi::c_int;
                        }
                        49 => {
                            (*gc).bg = 8 as ::core::ffi::c_int;
                        }
                        53 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int | GRID_ATTR_OVERLINE) as u_short;
                        }
                        55 => {
                            (*gc).attr =
                                ((*gc).attr as ::core::ffi::c_int & !GRID_ATTR_OVERLINE) as u_short;
                        }
                        59 => {
                            (*gc).us = 8 as ::core::ffi::c_int;
                        }
                        90 | 91 | 92 | 93 | 94 | 95 | 96 | 97 => {
                            (*gc).fg = n;
                        }
                        100 | 101 | 102 | 103 | 104 | 105 | 106 | 107 => {
                            (*gc).bg = n - 10 as ::core::ffi::c_int;
                        }
                        _ => {}
                    }
                }
            }
        }
        i = i.wrapping_add(1);
    }
}
unsafe extern "C" fn input_end_bel(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    log_debug(
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_end_bel\0".as_ptr() as *const ::core::ffi::c_char,
    );
    (*ictx).input_end = input_end_type::INPUT_END_BEL;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_enter_dcs(mut ictx: *mut input_ctx) {
    log_debug(
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_enter_dcs\0".as_ptr() as *const ::core::ffi::c_char,
    );
    input_clear(ictx);
    input_start_ground_timer(ictx);
    (*ictx).flags &= !INPUT_LAST;
}
unsafe extern "C" fn input_handle_decrqss(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = (*ictx).wp;
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut buf: *mut u_char = (*ictx).input_buf;
    let mut len: size_t = (*ictx).input_len;
    let mut s: *mut screen = (*sctx).s;
    let mut ps: ::core::ffi::c_int = 0;
    let mut opt_ps: ::core::ffi::c_int = 0;
    let mut blinking: ::core::ffi::c_int = 0;
    if len < 3 as size_t
        || *buf.offset(1isize) as ::core::ffi::c_int != ' ' as ::core::ffi::c_int
        || *buf.offset(2isize) as ::core::ffi::c_int != 'q' as ::core::ffi::c_int
    {
        input_reply(ictx, true, |reply| reply.bytes(b"\x1BP0$r\x1B\\"));
        return 0 as ::core::ffi::c_int;
    } else {
        if (*s).cstyle.0 == screen_cursor_style::SCREEN_CURSOR_BLOCK.0
            || (*s).cstyle.0 == screen_cursor_style::SCREEN_CURSOR_UNDERLINE.0
            || (*s).cstyle.0 == screen_cursor_style::SCREEN_CURSOR_BAR.0
        {
            blinking =
                ((*s).mode & MODE_CURSOR_BLINKING != 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
            match (*s).cstyle {
                screen_cursor_style::SCREEN_CURSOR_BLOCK => {
                    ps = if blinking != 0 {
                        1 as ::core::ffi::c_int
                    } else {
                        2 as ::core::ffi::c_int
                    };
                }
                screen_cursor_style::SCREEN_CURSOR_UNDERLINE => {
                    ps = if blinking != 0 {
                        3 as ::core::ffi::c_int
                    } else {
                        4 as ::core::ffi::c_int
                    };
                }
                screen_cursor_style::SCREEN_CURSOR_BAR => {
                    ps = if blinking != 0 {
                        5 as ::core::ffi::c_int
                    } else {
                        6 as ::core::ffi::c_int
                    };
                }
                _ => {
                    ps = 0 as ::core::ffi::c_int;
                }
            }
        } else {
            if !wp.is_null() {
                oo = (*wp).options;
            } else {
                oo = global_w_options;
            }
            opt_ps =
                options_get_number(oo, b"cursor-style\0".as_ptr() as *const ::core::ffi::c_char)
                    as ::core::ffi::c_int;
            if opt_ps < 0 as ::core::ffi::c_int || opt_ps > 6 as ::core::ffi::c_int {
                opt_ps = 0 as ::core::ffi::c_int;
            }
            ps = opt_ps;
        }
        log_debug(
            b"%s: DECRQSS cursor -> Ps=%d (cstyle=%d mode=%#x)\0".as_ptr()
                as *const ::core::ffi::c_char,
            b"input_handle_decrqss\0".as_ptr() as *const ::core::ffi::c_char,
            ps,
            (*s).cstyle.0,
            (*s).mode,
        );
        input_reply(ictx, true, |reply| write!(reply, "\x1BP1$r q{ps} q\x1B\\"));
        return 0 as ::core::ffi::c_int;
    };
}
unsafe extern "C" fn input_dcs_dispatch(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = (*ictx).wp;
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut buf: *mut u_char = (*ictx).input_buf;
    let mut len: size_t = (*ictx).input_len;
    let prefix: [::core::ffi::c_char; 6] =
        ::core::mem::transmute::<[u8; 6], [::core::ffi::c_char; 6]>(*b"tmux;\0");
    let prefixlen: u_int =
        ::core::mem::size_of::<[::core::ffi::c_char; 6]>().wrapping_sub(1usize) as u_int;
    let mut allow_passthrough: ::core::ffi::c_longlong = 0 as ::core::ffi::c_longlong;
    if wp.is_null() {
        oo = global_w_options;
    } else {
        oo = (*wp).options;
    }
    if (*ictx).flags & INPUT_DISCARD != 0 {
        log_debug(
            b"%s: %zu bytes (discard)\0".as_ptr() as *const ::core::ffi::c_char,
            b"input_dcs_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
            len,
        );
        return 0 as ::core::ffi::c_int;
    }
    if (*ictx).interm_len == 1 as size_t
        && (*ictx).interm_buf[0usize] as ::core::ffi::c_int == '$' as ::core::ffi::c_int
    {
        if len >= 1 as size_t
            && *buf.offset(0isize) as ::core::ffi::c_int == 'q' as ::core::ffi::c_int
        {
            return input_handle_decrqss(ictx);
        }
    }
    allow_passthrough = options_get_number(
        oo,
        b"allow-passthrough\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if allow_passthrough == 0 {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: \"%s\"\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_dcs_dispatch\0".as_ptr() as *const ::core::ffi::c_char,
        buf,
    );
    if len >= prefixlen as size_t
        && strncmp(
            buf as *const ::core::ffi::c_char,
            &raw const prefix as *const ::core::ffi::c_char,
            prefixlen as size_t,
        ) == 0 as ::core::ffi::c_int
    {
        screen_write_rawstring(
            sctx,
            buf.offset(prefixlen as isize),
            len.wrapping_sub(prefixlen as size_t) as u_int,
            (allow_passthrough == 2 as ::core::ffi::c_longlong) as ::core::ffi::c_int,
        );
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_enter_osc(mut ictx: *mut input_ctx) {
    log_debug(
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_enter_osc\0".as_ptr() as *const ::core::ffi::c_char,
    );
    input_clear(ictx);
    input_start_ground_timer(ictx);
    (*ictx).flags &= !INPUT_LAST;
}
unsafe extern "C" fn input_exit_osc(mut ictx: *mut input_ctx) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut wp: *mut window_pane = (*ictx).wp;
    let mut p: *mut u_char = (*ictx).input_buf;
    let mut option: u_int = 0;
    if (*ictx).flags & INPUT_DISCARD != 0 {
        return;
    }
    if (*ictx).input_len < 1 as size_t
        || (*p as ::core::ffi::c_int) < '0' as ::core::ffi::c_int
        || *p as ::core::ffi::c_int > '9' as ::core::ffi::c_int
    {
        return;
    }
    log_debug(
        b"%s: \"%s\" (end %s)\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_exit_osc\0".as_ptr() as *const ::core::ffi::c_char,
        p,
        if (*ictx).input_end.0 == input_end_type::INPUT_END_ST.0 {
            b"ST\0".as_ptr() as *const ::core::ffi::c_char
        } else {
            b"BEL\0".as_ptr() as *const ::core::ffi::c_char
        },
    );
    option = 0 as u_int;
    while *p as ::core::ffi::c_int >= '0' as ::core::ffi::c_int
        && *p as ::core::ffi::c_int <= '9' as ::core::ffi::c_int
    {
        let c2rust_fresh1 = p;
        p = p.offset(1);
        option = option
            .wrapping_mul(10 as u_int)
            .wrapping_add(*c2rust_fresh1 as u_int)
            .wrapping_sub('0' as u_int);
    }
    if *p as ::core::ffi::c_int != ';' as ::core::ffi::c_int
        && *p as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        return;
    }
    if *p as ::core::ffi::c_int == ';' as ::core::ffi::c_int {
        p = p.offset(1);
    }
    match option {
        0 | 2 => {
            if !wp.is_null()
                && options_get_number(
                    (*wp).options,
                    b"allow-set-title\0".as_ptr() as *const ::core::ffi::c_char,
                ) != 0
                && screen_set_title(
                    (*sctx).s,
                    p as *const ::core::ffi::c_char,
                    1 as ::core::ffi::c_int,
                ) != 0
            {
                input_fire_pane_title_changed(wp, p as *const ::core::ffi::c_char);
                server_redraw_window_borders((*wp).window);
                server_status_window((*wp).window);
            }
        }
        4 => {
            input_osc_4(ictx, p as *const ::core::ffi::c_char);
        }
        7 => {
            if !wp.is_null()
                && screen_set_path(
                    (*sctx).s,
                    p as *const ::core::ffi::c_char,
                    1 as ::core::ffi::c_int,
                ) != 0
            {
                server_redraw_window_borders((*wp).window);
                server_status_window((*wp).window);
            }
        }
        8 => {
            input_osc_8(ictx, p as *const ::core::ffi::c_char);
        }
        9 => {
            input_osc_9(ictx, p as *const ::core::ffi::c_char);
        }
        10 => {
            input_osc_10(ictx, p as *const ::core::ffi::c_char);
        }
        11 => {
            input_osc_11(ictx, p as *const ::core::ffi::c_char);
        }
        12 => {
            input_osc_12(ictx, p as *const ::core::ffi::c_char);
        }
        52 => {
            input_osc_52(ictx, p as *const ::core::ffi::c_char);
        }
        104 => {
            input_osc_104(ictx, p as *const ::core::ffi::c_char);
        }
        110 => {
            input_osc_110(ictx, p as *const ::core::ffi::c_char);
        }
        111 => {
            input_osc_111(ictx, p as *const ::core::ffi::c_char);
        }
        112 => {
            input_osc_112(ictx, p as *const ::core::ffi::c_char);
        }
        133 => {
            input_osc_133(ictx, p as *const ::core::ffi::c_char);
        }
        _ => {
            log_debug(
                b"%s: unknown '%u'\0".as_ptr() as *const ::core::ffi::c_char,
                b"input_exit_osc\0".as_ptr() as *const ::core::ffi::c_char,
                option,
            );
        }
    };
}
unsafe extern "C" fn input_enter_apc(mut ictx: *mut input_ctx) {
    log_debug(
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_enter_apc\0".as_ptr() as *const ::core::ffi::c_char,
    );
    input_clear(ictx);
    input_start_ground_timer(ictx);
    (*ictx).flags &= !INPUT_LAST;
}
unsafe extern "C" fn input_exit_apc(mut ictx: *mut input_ctx) {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut wp: *mut window_pane = (*ictx).wp;
    if (*ictx).flags & INPUT_DISCARD != 0 {
        return;
    }
    log_debug(
        b"%s: \"%s\"\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_exit_apc\0".as_ptr() as *const ::core::ffi::c_char,
        (*ictx).input_buf,
    );
    if !wp.is_null()
        && options_get_number(
            (*wp).options,
            b"allow-set-title\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0
        && screen_set_title(
            (*sctx).s,
            (*ictx).input_buf as *const ::core::ffi::c_char,
            1 as ::core::ffi::c_int,
        ) != 0
    {
        input_fire_pane_title_changed(wp, (*ictx).input_buf as *const ::core::ffi::c_char);
        server_redraw_window_borders((*wp).window);
        server_status_window((*wp).window);
    }
}
unsafe extern "C" fn input_enter_rename(mut ictx: *mut input_ctx) {
    log_debug(
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_enter_rename\0".as_ptr() as *const ::core::ffi::c_char,
    );
    input_clear(ictx);
    input_start_ground_timer(ictx);
    (*ictx).flags &= !INPUT_LAST;
}
unsafe extern "C" fn input_exit_rename(mut ictx: *mut input_ctx) {
    let mut wp: *mut window_pane = (*ictx).wp;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut o: *mut options_entry = ::core::ptr::null_mut::<options_entry>();
    if wp.is_null() {
        return;
    }
    if (*ictx).flags & INPUT_DISCARD != 0 {
        return;
    }
    if options_get_number(
        (*(*ictx).wp).options,
        b"allow-rename\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0
    {
        return;
    }
    log_debug(
        b"%s: \"%s\"\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_exit_rename\0".as_ptr() as *const ::core::ffi::c_char,
        (*ictx).input_buf,
    );
    if utf8_isvalid((*ictx).input_buf as *const ::core::ffi::c_char) == 0 {
        return;
    }
    w = (*wp).window as *mut window;
    if (*ictx).input_len == 0 as size_t {
        o = options_get_only(
            (*w).options,
            b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if !o.is_null() {
            options_remove_or_default(
                o,
                ::core::ptr::null::<::core::ffi::c_char>(),
                ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
            );
        }
        if options_get_number(
            (*w).options,
            b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0
        {
            window_set_name(
                w,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
                1 as ::core::ffi::c_int,
            );
        }
    } else {
        options_set_number(
            (*w).options,
            b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_longlong,
        );
        window_set_name(
            w,
            (*ictx).input_buf as *const ::core::ffi::c_char,
            1 as ::core::ffi::c_int,
        );
    }
    server_redraw_window_borders(w);
    server_status_window(w);
}
unsafe extern "C" fn input_top_bit_set(mut ictx: *mut input_ctx) -> ::core::ffi::c_int {
    let mut sctx: *mut screen_write_ctx = &raw mut (*ictx).ctx;
    let mut ud: *mut utf8_data = &raw mut (*ictx).utf8data;
    (*ictx).flags &= !INPUT_LAST;
    if (*ictx).utf8started == 0 {
        (*ictx).utf8started = 1 as ::core::ffi::c_int;
        if utf8_open(ud, (*ictx).ch as u_char).0 != utf8_state::UTF8_MORE.0 {
            input_stop_utf8(ictx);
        }
        return 0 as ::core::ffi::c_int;
    }
    match utf8_append(ud, (*ictx).ch as u_char) {
        utf8_state::UTF8_MORE => return 0 as ::core::ffi::c_int,
        utf8_state::UTF8_ERROR => {
            input_stop_utf8(ictx);
            return 0 as ::core::ffi::c_int;
        }
        utf8_state::UTF8_DONE | _ => {}
    }
    (*ictx).utf8started = 0 as ::core::ffi::c_int;
    log_debug(
        b"%s %hhu '%*s' (width %hhu)\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_top_bit_set\0".as_ptr() as *const ::core::ffi::c_char,
        (*ud).size as ::core::ffi::c_int,
        (*ud).size as ::core::ffi::c_int,
        &raw mut (*ud).data as *mut u_char,
        (*ud).width as ::core::ffi::c_int,
    );
    utf8_copy(&raw mut (*ictx).cell.cell.data, ud);
    screen_write_collect_add(sctx, &raw mut (*ictx).cell.cell);
    utf8_copy(&raw mut (*ictx).last, &raw mut (*ictx).cell.cell.data);
    (*ictx).flags |= INPUT_LAST;
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_osc_colour_reply(
    mut ictx: *mut input_ctx,
    mut add: ::core::ffi::c_int,
    mut n: u_int,
    mut idx: ::core::ffi::c_int,
    mut c: ::core::ffi::c_int,
    mut end_type: input_end_type,
) {
    let mut r: u_char = 0;
    let mut g: u_char = 0;
    let mut b: u_char = 0;
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if c != -1 as ::core::ffi::c_int {
        c = colour_force_rgb(c);
    }
    if c == -1 as ::core::ffi::c_int {
        return;
    }
    colour_split_rgb(c, &raw mut r, &raw mut g, &raw mut b);
    if end_type.0 == input_end_type::INPUT_END_BEL.0 {
        end = b"\x07\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        end = b"\x1B\\\0".as_ptr() as *const ::core::ffi::c_char;
    }
    input_reply(ictx, add != 0, |reply| {
        write!(reply, "\x1B]{n};");
        // Only OSC 4 names which palette entry it is answering about.
        if n == 4 as u_int {
            write!(reply, "{idx};");
        }
        write!(reply, "rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}");
        reply.c_str(end);
    });
}
unsafe extern "C" fn input_osc_4(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut next: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut idx: ::core::ffi::c_long = 0;
    let mut c: ::core::ffi::c_int = 0;
    let mut bad: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut redraw: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut palette: *mut colour_palette = (*ictx).palette;
    s = xstrdup(p);
    copy = s;
    while !s.is_null() && *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        idx = strtol(s, &raw mut next, 10 as ::core::ffi::c_int);
        let c2rust_fresh8 = next;
        next = next.offset(1);
        if *c2rust_fresh8 as ::core::ffi::c_int != ';' as ::core::ffi::c_int {
            bad = 1 as ::core::ffi::c_int;
            break;
        } else if idx < 0 as ::core::ffi::c_long || idx >= 256 as ::core::ffi::c_long {
            bad = 1 as ::core::ffi::c_int;
            break;
        } else {
            s = strsep(&raw mut next, b";\0".as_ptr() as *const ::core::ffi::c_char);
            if strcmp(s, b"?\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
                c = colour_palette_get(
                    palette,
                    (idx | COLOUR_FLAG_256 as ::core::ffi::c_long) as ::core::ffi::c_int,
                );
                if c != -1 as ::core::ffi::c_int {
                    input_osc_colour_reply(
                        ictx,
                        1 as ::core::ffi::c_int,
                        4 as u_int,
                        idx as ::core::ffi::c_int,
                        c,
                        (*ictx).input_end,
                    );
                    s = next;
                } else {
                    input_add_request(
                        ictx,
                        input_request_type::INPUT_REQUEST_PALETTE,
                        idx as ::core::ffi::c_int,
                    );
                    s = next;
                }
            } else {
                c = colour_parseX11(s);
                if c == -1 as ::core::ffi::c_int {
                    s = next;
                } else {
                    if colour_palette_set(palette, idx as ::core::ffi::c_int, c) != 0 {
                        redraw = 1 as ::core::ffi::c_int;
                    }
                    s = next;
                }
            }
        }
    }
    if bad != 0 {
        log_debug(b"bad OSC 4: %s\0".as_ptr() as *const ::core::ffi::c_char, p);
    }
    if redraw != 0 {
        screen_write_fullredraw(&raw mut (*ictx).ctx);
    }
    free(copy as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn input_osc_8(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    let mut hl: *mut hyperlinks = (*(*ictx).ctx.s).hyperlinks;
    let mut gc: *mut grid_cell = &raw mut (*ictx).cell.cell;
    let mut start: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut uri: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut id: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    start = p;
    '_bad: {
        loop {
            end = strpbrk(start, b":;\0".as_ptr() as *const ::core::ffi::c_char)
                as *const ::core::ffi::c_char;
            if end.is_null() {
                break;
            }
            if end.offset_from(start) >= 4isize
                && strncmp(
                    start,
                    b"id=\0".as_ptr() as *const ::core::ffi::c_char,
                    3 as size_t,
                ) == 0 as ::core::ffi::c_int
            {
                if !id.is_null() {
                    break '_bad;
                }
                id = xstrndup(
                    start.offset(3 as ::core::ffi::c_int as isize),
                    (end.offset_from(start) - 3isize) as size_t,
                );
            }
            if *end as ::core::ffi::c_int == ';' as ::core::ffi::c_int {
                break;
            }
            start = end.offset(1 as ::core::ffi::c_int as isize);
        }
        if !(end.is_null() || *end as ::core::ffi::c_int != ';' as ::core::ffi::c_int) {
            uri = end.offset(1 as ::core::ffi::c_int as isize);
            if *uri as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                (*gc).link = 0 as u_int;
                free(id as *mut ::core::ffi::c_void);
                return;
            }
            (*gc).link = hyperlinks_put(hl, uri, id);
            if id.is_null() {
                log_debug(
                    b"hyperlink (anonymous) %s = %u\0".as_ptr() as *const ::core::ffi::c_char,
                    uri,
                    (*gc).link,
                );
            } else {
                log_debug(
                    b"hyperlink (id=%s) %s = %u\0".as_ptr() as *const ::core::ffi::c_char,
                    id,
                    uri,
                    (*gc).link,
                );
            }
            free(id as *mut ::core::ffi::c_void);
            return;
        }
    }
    log_debug(b"bad OSC 8 %s\0".as_ptr() as *const ::core::ffi::c_char, p);
    free(id as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn input_set_progress_bar(
    mut ictx: *mut input_ctx,
    mut state: progress_bar_state,
    mut p: ::core::ffi::c_int,
) {
    screen_set_progress_bar((*ictx).ctx.s, state, p);
    if !(*ictx).wp.is_null() {
        server_redraw_window_borders((*(*ictx).wp).window);
        server_status_window((*(*ictx).wp).window);
    }
}
unsafe extern "C" fn input_osc_9(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    let mut pb: *const ::core::ffi::c_char = p;
    let mut state: progress_bar_state = progress_bar_state::PROGRESS_BAR_HIDDEN;
    let mut progress: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let c2rust_fresh3 = pb;
    pb = pb.offset(1);
    if *c2rust_fresh3 as ::core::ffi::c_int != '4' as ::core::ffi::c_int {
        return;
    }
    if *pb as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
        || *pb as ::core::ffi::c_int == ';' as ::core::ffi::c_int
            && *pb.offset(1isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        return;
    }
    let c2rust_fresh4 = pb;
    pb = pb.offset(1);
    if *c2rust_fresh4 as ::core::ffi::c_int != ';' as ::core::ffi::c_int {
        return;
    }
    '_bad: {
        if !((*pb as ::core::ffi::c_int) < '0' as ::core::ffi::c_int
            || *pb as ::core::ffi::c_int > '4' as ::core::ffi::c_int)
        {
            let c2rust_fresh5 = pb;
            pb = pb.offset(1);
            state = progress_bar_state(
                (*c2rust_fresh5 as ::core::ffi::c_int - '0' as ::core::ffi::c_int)
                    as ::core::ffi::c_uint,
            );
            if *pb as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
                || *pb as ::core::ffi::c_int == ';' as ::core::ffi::c_int
                    && *pb.offset(1isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
            {
                input_set_progress_bar(ictx, state, -1 as ::core::ffi::c_int);
                return;
            }
            let c2rust_fresh6 = pb;
            pb = pb.offset(1);
            if *c2rust_fresh6 as ::core::ffi::c_int == ';' as ::core::ffi::c_int {
                while *pb as ::core::ffi::c_int >= '0' as ::core::ffi::c_int
                    && *pb as ::core::ffi::c_int <= '9' as ::core::ffi::c_int
                {
                    if progress > 100 as ::core::ffi::c_int {
                        break '_bad;
                    }
                    let c2rust_fresh7 = pb;
                    pb = pb.offset(1);
                    progress = progress * 10 as ::core::ffi::c_int
                        + *c2rust_fresh7 as ::core::ffi::c_int
                        - '0' as ::core::ffi::c_int;
                }
                if !(*pb as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
                    || progress < 0 as ::core::ffi::c_int
                    || progress > 100 as ::core::ffi::c_int)
                {
                    input_set_progress_bar(ictx, state, progress);
                    return;
                }
            }
        }
    }
    log_debug(
        b"bad OSC 9;4 %s\0".as_ptr() as *const ::core::ffi::c_char,
        p,
    );
}
unsafe extern "C" fn input_osc_10(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    let mut wp: *mut window_pane = (*ictx).wp;
    let mut defaults: grid_cell = grid_cell {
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
    let mut c: ::core::ffi::c_int = 0;
    if strcmp(p, b"?\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        if wp.is_null() {
            return;
        }
        c = window_pane_get_fg_control_client(wp);
        if c == -1 as ::core::ffi::c_int {
            tty_default_colours(&raw mut defaults, wp, ::core::ptr::null_mut::<u_int>());
            if defaults.fg == 8 as ::core::ffi::c_int || defaults.fg == 9 as ::core::ffi::c_int {
                c = window_pane_get_fg(wp);
            } else {
                c = defaults.fg;
            }
        }
        input_osc_colour_reply(
            ictx,
            1 as ::core::ffi::c_int,
            10 as u_int,
            0 as ::core::ffi::c_int,
            c,
            (*ictx).input_end,
        );
        return;
    }
    c = colour_parseX11(p);
    if c == -1 as ::core::ffi::c_int {
        log_debug(
            b"bad OSC 10: %s\0".as_ptr() as *const ::core::ffi::c_char,
            p,
        );
        return;
    }
    if !(*ictx).palette.is_null() {
        (*(*ictx).palette).fg = c;
        if !wp.is_null() {
            (*wp).flags |= PANE_STYLECHANGED;
        }
        screen_write_fullredraw(&raw mut (*ictx).ctx);
    }
}
unsafe extern "C" fn input_osc_110(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    let mut wp: *mut window_pane = (*ictx).wp;
    if *p as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        return;
    }
    if !(*ictx).palette.is_null() {
        (*(*ictx).palette).fg = 8 as ::core::ffi::c_int;
        if !wp.is_null() {
            (*wp).flags |= PANE_STYLECHANGED;
        }
        screen_write_fullredraw(&raw mut (*ictx).ctx);
    }
}
unsafe extern "C" fn input_osc_11(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    let mut wp: *mut window_pane = (*ictx).wp;
    let mut c: ::core::ffi::c_int = 0;
    if strcmp(p, b"?\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        if wp.is_null() {
            return;
        }
        c = window_pane_get_bg(wp);
        input_osc_colour_reply(
            ictx,
            1 as ::core::ffi::c_int,
            11 as u_int,
            0 as ::core::ffi::c_int,
            c,
            (*ictx).input_end,
        );
        return;
    }
    c = colour_parseX11(p);
    if c == -1 as ::core::ffi::c_int {
        log_debug(
            b"bad OSC 11: %s\0".as_ptr() as *const ::core::ffi::c_char,
            p,
        );
        return;
    }
    if !(*ictx).palette.is_null() {
        (*(*ictx).palette).bg = c;
        if !wp.is_null() {
            (*wp).flags |= PANE_STYLECHANGED | PANE_THEMECHANGED;
        }
        screen_write_fullredraw(&raw mut (*ictx).ctx);
    }
}
unsafe extern "C" fn input_osc_111(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    let mut wp: *mut window_pane = (*ictx).wp;
    if *p as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        return;
    }
    if !(*ictx).palette.is_null() {
        (*(*ictx).palette).bg = 8 as ::core::ffi::c_int;
        if !wp.is_null() {
            (*wp).flags |= PANE_STYLECHANGED | PANE_THEMECHANGED;
        }
        screen_write_fullredraw(&raw mut (*ictx).ctx);
    }
}
unsafe extern "C" fn input_osc_12(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    let mut wp: *mut window_pane = (*ictx).wp;
    let mut c: ::core::ffi::c_int = 0;
    if strcmp(p, b"?\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        if !wp.is_null() {
            c = (*(*ictx).ctx.s).ccolour;
            if c == -1 as ::core::ffi::c_int {
                c = (*(*ictx).ctx.s).default_ccolour;
            }
            input_osc_colour_reply(
                ictx,
                1 as ::core::ffi::c_int,
                12 as u_int,
                0 as ::core::ffi::c_int,
                c,
                (*ictx).input_end,
            );
        }
        return;
    }
    c = colour_parseX11(p);
    if c == -1 as ::core::ffi::c_int {
        log_debug(
            b"bad OSC 12: %s\0".as_ptr() as *const ::core::ffi::c_char,
            p,
        );
        return;
    }
    screen_set_cursor_colour((*ictx).ctx.s, c);
}
unsafe extern "C" fn input_osc_112(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    if *p as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        screen_set_cursor_colour((*ictx).ctx.s, -1 as ::core::ffi::c_int);
    }
}
unsafe extern "C" fn input_osc_133_exit_status(
    mut p: *const ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut status: ::core::ffi::c_longlong = 0;
    if *p.offset(1isize) as ::core::ffi::c_int != ';' as ::core::ffi::c_int
        || *p.offset(2isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
        || strchr(
            p.offset(2 as ::core::ffi::c_int as isize),
            '=' as ::core::ffi::c_int,
        ) as *const ::core::ffi::c_char
            == p.offset(2 as ::core::ffi::c_int as isize)
    {
        return 0 as ::core::ffi::c_int;
    }
    end = strchr(
        p.offset(2 as ::core::ffi::c_int as isize),
        ';' as ::core::ffi::c_int,
    ) as *const ::core::ffi::c_char;
    if end == p.offset(2 as ::core::ffi::c_int as isize) {
        return 0 as ::core::ffi::c_int;
    }
    if end.is_null() {
        copy = xstrdup(p.offset(2 as ::core::ffi::c_int as isize));
    } else {
        copy = xstrndup(
            p.offset(2 as ::core::ffi::c_int as isize),
            end.offset_from(p.offset(2 as ::core::ffi::c_int as isize)) as size_t,
        );
    }
    if !strchr(copy, '=' as ::core::ffi::c_int).is_null() {
        free(copy as *mut ::core::ffi::c_void);
        return 0 as ::core::ffi::c_int;
    }
    status = strtonum(
        copy,
        0 as ::core::ffi::c_longlong,
        255 as ::core::ffi::c_longlong,
        &raw mut errstr,
    );
    free(copy as *mut ::core::ffi::c_void);
    if !errstr.is_null() {
        return 255 as ::core::ffi::c_int;
    }
    return status as ::core::ffi::c_int;
}
unsafe extern "C" fn input_fire_command_event(
    mut wp: *mut window_pane,
    mut name: *const ::core::ffi::c_char,
) {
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
    let mut tstart: time_t = (*wp).cmd_start_time;
    let mut end: time_t = 0;
    let mut tend: time_t = (*wp).cmd_end_time;
    ep = event_payload_create();
    cmd_find_from_pane(&raw mut fs, wp, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    if !fs.s.is_null() {
        event_payload_set_session(
            ep,
            b"session\0".as_ptr() as *const ::core::ffi::c_char,
            fs.s,
        );
    }
    if !fs.wl.is_null() {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            (*fs.wl).idx,
        );
    }
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).window,
    );
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    if (*wp).cmd_status != -1 as ::core::ffi::c_int {
        event_payload_set_int(
            ep,
            b"command_status\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp).cmd_status,
        );
    }
    if tstart != 0 as time_t {
        event_payload_set_time(
            ep,
            b"command_start_time\0".as_ptr() as *const ::core::ffi::c_char,
            tstart,
        );
    }
    if tend != 0 as time_t {
        event_payload_set_time(
            ep,
            b"command_end_time\0".as_ptr() as *const ::core::ffi::c_char,
            tend,
        );
    }
    if tstart != 0 as time_t {
        if (*wp).flags & PANE_CMDRUNNING != 0 {
            end = time(::core::ptr::null_mut::<time_t>());
        } else {
            end = tend;
        }
        if end < tstart {
            end = tstart;
        }
        end -= tstart;
        event_payload_set_uint(
            ep,
            b"command_duration\0".as_ptr() as *const ::core::ffi::c_char,
            end as u_int,
        );
    }
    events_fire(name, ep);
}
unsafe extern "C" fn input_osc_133(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    let mut wp: *mut window_pane = (*ictx).wp;
    let mut s: *mut screen = (*ictx).ctx.s;
    let mut gd: *mut grid = (*s).grid;
    let mut line: u_int = (*s).cy.wrapping_add((*gd).hsize);
    let mut gl: *mut grid_line = ::core::ptr::null_mut::<grid_line>();
    let mut cp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut status: ::core::ffi::c_int = 0;
    if line < (*gd).hsize.wrapping_add((*gd).sy) {
        gl = grid_get_line(gd, line);
    }
    match *p as ::core::ffi::c_int {
        65 | 78 => {
            if !gl.is_null() {
                memset(
                    &raw mut (*gl).osc133_data as *mut ::core::ffi::c_void,
                    0 as ::core::ffi::c_int,
                    ::core::mem::size_of::<osc133_data>(),
                );
                (*gl).osc133_data.prompt_col = (*s).cx as u_short;
                (*gl).flags =
                    ((*gl).flags as ::core::ffi::c_int | GRID_LINE_START_PROMPT) as u_short;
            }
            if !wp.is_null() {
                (*wp).last_prompt_time = time(::core::ptr::null_mut::<time_t>());
                events_fire_pane(
                    b"pane-shell-prompt\0".as_ptr() as *const ::core::ffi::c_char,
                    wp,
                );
            }
        }
        80 => {
            if !gl.is_null() {
                cp = strstr(p, b";k=s\0".as_ptr() as *const ::core::ffi::c_char)
                    as *const ::core::ffi::c_char;
                if !cp.is_null()
                    && (*cp.offset(4isize) as ::core::ffi::c_int == ';' as ::core::ffi::c_int
                        || *cp.offset(4isize) as ::core::ffi::c_int == '\0' as ::core::ffi::c_int)
                {
                    (*gl).flags =
                        ((*gl).flags as ::core::ffi::c_int | GRID_LINE_SECOND_PROMPT) as u_short;
                } else {
                    (*gl).flags =
                        ((*gl).flags as ::core::ffi::c_int | GRID_LINE_START_PROMPT) as u_short;
                }
                (*gl).osc133_data.prompt_col = (*s).cx as u_short;
            }
        }
        66 | 73 => {
            if !gl.is_null() {
                (*gl).flags =
                    ((*gl).flags as ::core::ffi::c_int | GRID_LINE_START_COMMAND) as u_short;
                (*gl).osc133_data.cmd_col = (*s).cx as u_short;
            }
        }
        67 => {
            if !gl.is_null() {
                (*gl).flags =
                    ((*gl).flags as ::core::ffi::c_int | GRID_LINE_START_OUTPUT) as u_short;
                (*gl).osc133_data.out_start_col = (*s).cx as u_short;
            }
            if !wp.is_null() {
                (*wp).cmd_start_time = time(::core::ptr::null_mut::<time_t>());
                (*wp).cmd_end_time = 0 as time_t;
                (*wp).flags |= PANE_CMDRUNNING;
                (*wp).cmd_status = -1 as ::core::ffi::c_int;
                input_fire_command_event(
                    wp,
                    b"pane-command-started\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
        }
        68 => {
            status = input_osc_133_exit_status(p);
            if !wp.is_null() {
                (*wp).cmd_end_time = time(::core::ptr::null_mut::<time_t>());
                (*wp).flags &= !PANE_CMDRUNNING;
                (*wp).cmd_status = status;
                input_fire_command_event(
                    wp,
                    b"pane-command-finished\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            if !gl.is_null() {
                (*gl).flags = ((*gl).flags as ::core::ffi::c_int | GRID_LINE_END_OUTPUT) as u_short;
                (*gl).osc133_data.out_end_col = (*s).cx as u_short;
                (*gl).osc133_data.exit_status = status as u_char;
            }
        }
        _ => {}
    };
}
unsafe extern "C" fn input_osc_52_reply(mut ictx: *mut input_ctx, mut clip: ::core::ffi::c_char) {
    let mut pb: *mut paste_buffer = ::core::ptr::null_mut::<paste_buffer>();
    let mut state: ::core::ffi::c_int = 0;
    let mut buf: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    state = options_get_number(
        global_options,
        b"get-clipboard\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    if state == 0 as ::core::ffi::c_int {
        return;
    }
    if state == 1 as ::core::ffi::c_int {
        pb = paste_get_top(::core::ptr::null_mut::<*mut ::core::ffi::c_char>());
        if pb.is_null() {
            return;
        }
        buf = paste_buffer_data(pb, &raw mut len);
        if (*ictx).input_end.0 == input_end_type::INPUT_END_BEL.0 {
            input_reply_clipboard(
                ictx,
                buf,
                len,
                b"\x07\0".as_ptr() as *const ::core::ffi::c_char,
                clip,
            );
        } else {
            input_reply_clipboard(
                ictx,
                buf,
                len,
                b"\x1B\\\0".as_ptr() as *const ::core::ffi::c_char,
                clip,
            );
        }
        return;
    }
    input_add_request(
        ictx,
        input_request_type::INPUT_REQUEST_CLIPBOARD,
        (*ictx).input_end.0 as ::core::ffi::c_int,
    );
}
unsafe extern "C" fn input_osc_52_parse(
    mut ictx: *mut input_ctx,
    mut p: *const ::core::ffi::c_char,
    mut out: *mut *mut u_char,
    mut outlen: *mut ::core::ffi::c_int,
    mut clip: *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut end: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    let mut allow: *const ::core::ffi::c_char =
        b"cpqs01234567\0".as_ptr() as *const ::core::ffi::c_char;
    let mut i: u_int = 0;
    let mut j: u_int = 0 as u_int;
    if options_get_number(
        global_options,
        b"set-clipboard\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 2 as ::core::ffi::c_longlong
    {
        return 0 as ::core::ffi::c_int;
    }
    end = strchr(p, ';' as ::core::ffi::c_int) as *const ::core::ffi::c_char;
    if end.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    end = end.offset(1);
    if *end as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_osc_52_parse\0".as_ptr() as *const ::core::ffi::c_char,
        end,
    );
    i = 0 as u_int;
    while p.offset(i as isize) != end {
        if !(strchr(allow, *p.offset(i as isize) as ::core::ffi::c_int)
            as *const ::core::ffi::c_char)
            .is_null()
            && strchr(clip, *p.offset(i as isize) as ::core::ffi::c_int).is_null()
        {
            let c2rust_fresh2 = j;
            j = j.wrapping_add(1);
            *clip.offset(c2rust_fresh2 as isize) = *p.offset(i as isize);
        }
        i = i.wrapping_add(1);
    }
    log_debug(
        b"%s: %.*s %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_osc_52_parse\0".as_ptr() as *const ::core::ffi::c_char,
        (end.offset_from(p) - 1isize) as ::core::ffi::c_int,
        p,
        clip,
    );
    if strcmp(end, b"?\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        input_osc_52_reply(ictx, *clip);
        return 0 as ::core::ffi::c_int;
    }
    len = strlen(end)
        .wrapping_add(3 as size_t)
        .wrapping_div(4 as size_t)
        .wrapping_mul(3 as size_t);
    if len == 0 as size_t {
        return 0 as ::core::ffi::c_int;
    }
    *out = xmalloc(len) as *mut u_char;
    // Zeroed first so the fresh allocation can be viewed as an initialised slice.
    ::core::ptr::write_bytes(*out, 0, len);
    *outlen = crate::platform::base64::b64_pton(
        ::core::ffi::CStr::from_ptr(end).to_bytes(),
        ::core::slice::from_raw_parts_mut(*out, len),
    )
    .map_or(-1, |n| n as ::core::ffi::c_int);
    if *outlen == -1 as ::core::ffi::c_int {
        free(*out as *mut ::core::ffi::c_void);
        *out = ::core::ptr::null_mut::<u_char>();
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_osc_52(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    let mut wp: *mut window_pane = (*ictx).wp;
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
    let mut out: *mut u_char = ::core::ptr::null_mut::<u_char>();
    let mut outlen: ::core::ffi::c_int = 0;
    let mut clip: [::core::ffi::c_char; 13] = ::core::mem::transmute::<
        [u8; 13],
        [::core::ffi::c_char; 13],
    >(*b"\0\0\0\0\0\0\0\0\0\0\0\0\0");
    if input_osc_52_parse(
        ictx,
        p,
        &raw mut out,
        &raw mut outlen,
        &raw mut clip as *mut ::core::ffi::c_char,
    ) == 0
    {
        return;
    }
    if wp.is_null() {
        if (*ictx).c.is_null() {
            free(out as *mut ::core::ffi::c_void);
            return;
        }
        tty_set_selection(
            &raw mut (*(*ictx).c).tty,
            &raw mut clip as *mut ::core::ffi::c_char,
            out as *const ::core::ffi::c_char,
            outlen as size_t,
        );
        paste_add(
            ::core::ptr::null::<::core::ffi::c_char>(),
            out as *mut ::core::ffi::c_char,
            outlen as size_t,
        );
    } else {
        screen_write_start_pane(&raw mut ctx, wp, ::core::ptr::null_mut::<screen>());
        screen_write_setselection(
            &raw mut ctx,
            &raw mut clip as *mut ::core::ffi::c_char,
            out,
            outlen as u_int,
        );
        screen_write_stop(&raw mut ctx);
        events_fire_pane(
            b"pane-set-clipboard\0".as_ptr() as *const ::core::ffi::c_char,
            wp,
        );
        paste_add(
            ::core::ptr::null::<::core::ffi::c_char>(),
            out as *mut ::core::ffi::c_char,
            outlen as size_t,
        );
    };
}
unsafe extern "C" fn input_osc_104(mut ictx: *mut input_ctx, mut p: *const ::core::ffi::c_char) {
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut idx: ::core::ffi::c_long = 0;
    let mut bad: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut redraw: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if *p as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        colour_palette_clear((*ictx).palette);
        screen_write_fullredraw(&raw mut (*ictx).ctx);
        return;
    }
    s = xstrdup(p);
    copy = s;
    while *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        idx = strtol(s, &raw mut s, 10 as ::core::ffi::c_int);
        if *s as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
            && *s as ::core::ffi::c_int != ';' as ::core::ffi::c_int
        {
            bad = 1 as ::core::ffi::c_int;
            break;
        } else if idx < 0 as ::core::ffi::c_long || idx >= 256 as ::core::ffi::c_long {
            bad = 1 as ::core::ffi::c_int;
            break;
        } else {
            if colour_palette_set(
                (*ictx).palette,
                idx as ::core::ffi::c_int,
                -1 as ::core::ffi::c_int,
            ) != 0
            {
                redraw = 1 as ::core::ffi::c_int;
            }
            if *s as ::core::ffi::c_int == ';' as ::core::ffi::c_int {
                s = s.offset(1);
            }
        }
    }
    if bad != 0 {
        log_debug(
            b"bad OSC 104: %s\0".as_ptr() as *const ::core::ffi::c_char,
            p,
        );
    }
    if redraw != 0 {
        screen_write_fullredraw(&raw mut (*ictx).ctx);
    }
    free(copy as *mut ::core::ffi::c_void);
}
unsafe fn input_reply_clipboard(
    ictx: *mut input_ctx,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut end: *const ::core::ffi::c_char,
    mut clip: ::core::ffi::c_char,
) {
    let mut out: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut outlen: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if !buf.is_null() && len != 0 as size_t {
        if len
            >= (INT_MAX as size_t)
                .wrapping_mul(3 as size_t)
                .wrapping_div(4 as size_t)
                .wrapping_sub(1 as size_t)
        {
            return;
        }
        outlen = (4 as size_t)
            .wrapping_mul(len.wrapping_add(2 as size_t).wrapping_div(3 as size_t))
            .wrapping_add(1 as size_t) as ::core::ffi::c_int;
        out = xmalloc(outlen as size_t) as *mut ::core::ffi::c_char;
        // Zeroed first so the fresh allocation can be viewed as an initialised slice.
        ::core::ptr::write_bytes(out, 0, outlen as usize);
        outlen = crate::platform::base64::b64_ntop(
            ::core::slice::from_raw_parts(buf.cast::<u8>(), len),
            ::core::slice::from_raw_parts_mut(out.cast::<u8>(), outlen as usize),
        )
        .map_or(-1, |n| n as ::core::ffi::c_int);
        if outlen == -1 as ::core::ffi::c_int {
            free(out as *mut ::core::ffi::c_void);
            return;
        }
    }
    input_write_reply(ictx, b"\x1B]52;".as_ptr(), 5);
    if clip as ::core::ffi::c_int != 0 as ::core::ffi::c_int {
        input_write_reply(ictx, (&raw mut clip).cast(), 1);
    }
    input_write_reply(ictx, b";".as_ptr(), 1);
    if outlen != 0 as ::core::ffi::c_int {
        input_write_reply(ictx, out.cast(), outlen as size_t);
    }
    input_write_reply(ictx, end.cast(), strlen(end));
    free(out as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_set_buffer_size(mut buffer_size: size_t) {
    log_debug(
        b"%s: %lu -> %lu\0".as_ptr() as *const ::core::ffi::c_char,
        b"input_set_buffer_size\0".as_ptr() as *const ::core::ffi::c_char,
        input_buffer_size,
        buffer_size,
    );
    input_buffer_size = buffer_size;
}
unsafe extern "C" fn input_request_timer_callback(
    _fd: ::core::ffi::c_int,
    _events: ::core::ffi::c_short,
    mut arg: *mut ::core::ffi::c_void,
) {
    let mut ictx: *mut input_ctx = arg as *mut input_ctx;
    let mut ir: *mut input_request = ::core::ptr::null_mut::<input_request>();
    let mut ir1: *mut input_request = ::core::ptr::null_mut::<input_request>();
    let mut t: uint64_t = get_timer();
    ir = (*ictx).requests.tqh_first as *mut input_request;
    while !ir.is_null() && {
        ir1 = (*ir).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if (*ir).t < t.wrapping_sub(INPUT_REQUEST_TIMEOUT as uint64_t) {
            if (*ir).r#type.0 == input_request_type::INPUT_REQUEST_QUEUE.0 {
                input_send_queued_reply(ir);
            }
            input_free_request(ir);
        }
        ir = ir1;
    }
    if (*ictx).request_count != 0 as u_int {
        input_start_request_timer(ictx);
    }
}
unsafe extern "C" fn input_start_request_timer(mut ictx: *mut input_ctx) {
    input_arm_deadline(
        ictx,
        DeadlineKind::InputRequest,
        Instant::now() + Duration::from_micros(100_000),
    );
}
unsafe extern "C" fn input_make_request(
    mut ictx: *mut input_ctx,
    mut r#type: input_request_type,
) -> *mut input_request {
    let request = Box::try_new(input_request {
        c: ::core::ptr::null_mut(),
        ictx,
        r#type,
        t: get_timer(),
        end: input_end_type::INPUT_END_ST,
        idx: 0,
        reply: None,
        entry: C2Rust_Unnamed_31 {
            tqe_next: ::core::ptr::null_mut(),
            tqe_prev: ::core::ptr::null_mut(),
        },
        centry: C2Rust_Unnamed_30 {
            tqe_next: ::core::ptr::null_mut(),
            tqe_prev: ::core::ptr::null_mut(),
        },
    })
    .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
    let ir = Box::into_raw(request);
    (*ictx).request_count = (*ictx).request_count.wrapping_add(1);
    if (*ictx).request_count == 1 as u_int {
        input_start_request_timer(ictx);
    }
    (*ir).entry.tqe_next = ::core::ptr::null_mut::<input_request>();
    (*ir).entry.tqe_prev = (*ictx).requests.tqh_last as *mut *mut input_request;
    *(*ictx).requests.tqh_last = ir as *mut input_request;
    (*ictx).requests.tqh_last = &raw mut (*ir).entry.tqe_next as *mut *mut input_request;
    return ir;
}
unsafe extern "C" fn input_free_request(mut ir: *mut input_request) {
    let mut ictx: *mut input_ctx = (*ir).ictx;
    if !(*ir).c.is_null() {
        if !(*ir).centry.tqe_next.is_null() {
            (*(*ir).centry.tqe_next).centry.tqe_prev = (*ir).centry.tqe_prev;
        } else {
            (*(*ir).c).input_requests.tqh_last = (*ir).centry.tqe_prev as *mut *mut input_request;
        }
        *(*ir).centry.tqe_prev = (*ir).centry.tqe_next;
    }
    (*ictx).request_count = (*ictx).request_count.wrapping_sub(1);
    if !(*ir).entry.tqe_next.is_null() {
        (*(*ir).entry.tqe_next).entry.tqe_prev = (*ir).entry.tqe_prev;
    } else {
        (*ictx).requests.tqh_last = (*ir).entry.tqe_prev as *mut *mut input_request;
    }
    *(*ir).entry.tqe_prev = (*ir).entry.tqe_next;
    drop(Box::from_raw(ir));
}
unsafe extern "C" fn input_add_request(
    mut ictx: *mut input_ctx,
    mut r#type: input_request_type,
    mut idx: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = (*ictx).wp;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut ir: *mut input_request = ::core::ptr::null_mut::<input_request>();
    let mut s: [::core::ffi::c_char; 64] = [0; 64];
    if wp.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    w = (*wp).window as *mut window;
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        if (*r#loop).flags & CLIENT_UNATTACHEDFLAGS as uint64_t == 0 {
            if !((*r#loop).session.is_null() || session_has((*r#loop).session, w) == 0) {
                if !(*r#loop).tty.flags & TTY_STARTED == 0 {
                    if c.is_null() {
                        c = r#loop;
                    } else if if (*r#loop).activity_time.tv_sec == (*c).activity_time.tv_sec {
                        ((*r#loop).activity_time.tv_usec > (*c).activity_time.tv_usec)
                            as ::core::ffi::c_int
                    } else {
                        ((*r#loop).activity_time.tv_sec > (*c).activity_time.tv_sec)
                            as ::core::ffi::c_int
                    } != 0
                    {
                        c = r#loop;
                    }
                }
            }
        }
        r#loop = (*r#loop).entry.tqe_next;
    }
    if c.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    ir = input_make_request(ictx, r#type);
    (*ir).c = c;
    (*ir).idx = idx;
    (*ir).end = (*ictx).input_end;
    (*ir).centry.tqe_next = ::core::ptr::null_mut::<input_request>();
    (*ir).centry.tqe_prev = (*c).input_requests.tqh_last as *mut *mut input_request;
    *(*c).input_requests.tqh_last = ir as *mut input_request;
    (*c).input_requests.tqh_last = &raw mut (*ir).centry.tqe_next as *mut *mut input_request;
    match r#type {
        input_request_type::INPUT_REQUEST_PALETTE => {
            xsnprintf(
                &raw mut s as *mut ::core::ffi::c_char,
                ::core::mem::size_of::<[::core::ffi::c_char; 64]>(),
                b"\x1B]4;%d;?\x1B\\\0".as_ptr() as *const ::core::ffi::c_char,
                idx,
            );
            tty_puts(&raw mut (*c).tty, &raw mut s as *mut ::core::ffi::c_char);
        }
        input_request_type::INPUT_REQUEST_CLIPBOARD => {
            tty_putcode_ss(
                &raw mut (*c).tty,
                tty_code_code::TTYC_MS,
                b"\0".as_ptr() as *const ::core::ffi::c_char,
                b"?\0".as_ptr() as *const ::core::ffi::c_char,
            );
        }
        input_request_type::INPUT_REQUEST_QUEUE | _ => {}
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn input_request_palette_reply(
    mut ir: *mut input_request,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut pd: *mut input_request_palette_data = data as *mut input_request_palette_data;
    input_osc_colour_reply(
        (*ir).ictx,
        0 as ::core::ffi::c_int,
        4 as u_int,
        (*pd).idx,
        (*pd).c,
        (*ir).end,
    );
}
unsafe extern "C" fn input_request_clipboard_reply(
    mut ir: *mut input_request,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut ictx: *mut input_ctx = (*ir).ictx;
    let mut cd: *mut input_request_clipboard_data = data as *mut input_request_clipboard_data;
    let mut state: ::core::ffi::c_int = 0;
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    state = options_get_number(
        global_options,
        b"get-clipboard\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    if state == 0 as ::core::ffi::c_int || state == 1 as ::core::ffi::c_int {
        return;
    }
    if state == 3 as ::core::ffi::c_int {
        copy = xmalloc((*cd).len) as *mut ::core::ffi::c_char;
        memcpy(
            copy as *mut ::core::ffi::c_void,
            (*cd).buf as *const ::core::ffi::c_void,
            (*cd).len,
        );
        paste_add(::core::ptr::null::<::core::ffi::c_char>(), copy, (*cd).len);
    }
    if (*ir).idx == input_end_type::INPUT_END_BEL.0 as ::core::ffi::c_int {
        input_reply_clipboard(
            ictx,
            (*cd).buf,
            (*cd).len,
            b"\x07\0".as_ptr() as *const ::core::ffi::c_char,
            (*cd).clip,
        );
    } else {
        input_reply_clipboard(
            ictx,
            (*cd).buf,
            (*cd).len,
            b"\x1B\\\0".as_ptr() as *const ::core::ffi::c_char,
            (*cd).clip,
        );
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_request_reply(
    mut c: *mut client,
    mut r#type: input_request_type,
    mut data: *mut ::core::ffi::c_void,
) {
    let mut ir: *mut input_request = ::core::ptr::null_mut::<input_request>();
    let mut ir1: *mut input_request = ::core::ptr::null_mut::<input_request>();
    let mut found: *mut input_request = ::core::ptr::null_mut::<input_request>();
    let mut pd: *mut input_request_palette_data = data as *mut input_request_palette_data;
    let mut complete: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    ir = (*c).input_requests.tqh_first as *mut input_request;
    while !ir.is_null() && {
        ir1 = (*ir).centry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if (*ir).r#type.0 != r#type.0 {
            input_free_request(ir);
        } else if r#type.0 == input_request_type::INPUT_REQUEST_PALETTE.0 {
            if (*pd).idx != (*ir).idx {
                input_free_request(ir);
            } else {
                found = ir;
                break;
            }
        } else if r#type.0 == input_request_type::INPUT_REQUEST_CLIPBOARD.0 {
            found = ir;
            break;
        }
        ir = ir1;
    }
    if found.is_null() {
        return;
    }
    ir = (*(*found).ictx).requests.tqh_first as *mut input_request;
    while !ir.is_null() && {
        ir1 = (*ir).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if complete != 0 && (*ir).r#type.0 != input_request_type::INPUT_REQUEST_QUEUE.0 {
            break;
        }
        if (*ir).r#type.0 == input_request_type::INPUT_REQUEST_QUEUE.0 {
            input_send_queued_reply(ir);
        } else if ir == found {
            if (*ir).r#type.0 == input_request_type::INPUT_REQUEST_PALETTE.0 {
                input_request_palette_reply(ir, data);
            } else if (*ir).r#type.0 == input_request_type::INPUT_REQUEST_CLIPBOARD.0 {
                input_request_clipboard_reply(ir, data);
            }
            complete = 1 as ::core::ffi::c_int;
        }
        input_free_request(ir);
        ir = ir1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn input_cancel_requests(mut c: *mut client) {
    let mut ir: *mut input_request = ::core::ptr::null_mut::<input_request>();
    let mut ir1: *mut input_request = ::core::ptr::null_mut::<input_request>();
    ir = (*c).input_requests.tqh_first as *mut input_request;
    while !ir.is_null() && {
        ir1 = (*ir).centry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        input_free_request(ir);
        ir = ir1;
    }
}

#[cfg(test)]
mod tests {
    mod input_allocation {
        use std::process::Command;

        use crate::app::core::CoreState;
        use crate::app::log::{log_add_level, log_open};
        use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

        use super::super::{
            INPUT_CTX_ALIGNMENT, InputContextAllocation, input_deadline_state, input_free,
            input_free_request, input_init, input_make_request, input_request_type,
        };

        const INPUT_ALLOC_FAILURE_CHILD_ENV: &str = "SOMA_INPUT_ALLOC_FAILURE_CHILD";
        const INPUT_ALLOC_FAILURE_CHILD_TEST: &str =
            "terminal::input::tests::input_allocation::input_ctx_allocation_failure_child";

        #[test]
        fn input_context_box_is_aligned_zeroed_and_unregisters_on_drop() {
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let allocation = unsafe { InputContextAllocation::new(handle) };
            let context = &raw const allocation.context;
            assert_eq!(context.addr() % INPUT_CTX_ALIGNMENT, 0);
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    context.cast::<u8>(),
                    core::mem::size_of_val(&allocation.context),
                )
            };
            assert!(bytes.iter().all(|byte| *byte == 0));
            assert_eq!(unsafe { handle.input_context_count() }, 1);
            drop(allocation);
            assert_eq!(unsafe { handle.input_context_count() }, 0);
        }

        #[test]
        fn input_context_is_the_aligned_allocation_prefix() {
            assert_eq!(INPUT_CTX_ALIGNMENT, 64);
            assert_eq!(core::mem::offset_of!(InputContextAllocation, context), 0);
        }

        #[test]
        fn input_request_box_lifecycle_preserves_parser_queue_and_deadline_cleanup() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let input = unsafe {
                input_init(
                    handle,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            let owner = DeadlineOwner::Input(unsafe { input_deadline_state(input) }.owner);

            let request =
                unsafe { input_make_request(input, input_request_type::INPUT_REQUEST_QUEUE) };
            assert_eq!(unsafe { (*input).request_count }, 1);
            assert_eq!(unsafe { (*input).requests.tqh_first }, request);
            assert_eq!(unsafe { handle.deadline_count() }, 1);
            assert!(unsafe { handle.is_armed(owner, DeadlineKind::InputRequest) });

            unsafe { input_free_request(request) };
            assert_eq!(unsafe { (*input).request_count }, 0);
            assert!(unsafe { (*input).requests.tqh_first }.is_null());
            assert_eq!(unsafe { (*input).requests.tqh_last }, unsafe {
                &raw mut (*input).requests.tqh_first
            });

            unsafe { input_free(input) };
            assert_eq!(unsafe { handle.input_context_count() }, 0);
            assert_eq!(unsafe { handle.deadline_count() }, 0);
        }

        #[test]
        fn input_ctx_allocation_failure_preserves_xcalloc_fatal_contract() {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
            let run_root = root.join("_ref/tmp").join(format!(
                "input-posix-memalign-failure-{}",
                std::process::id()
            ));
            std::fs::create_dir(&run_root)
                .expect("failed to create allocation-failure test directory");
            let preload = run_root.join("input-posix-memalign-failure.so");
            let compile = Command::new("/usr/bin/timeout")
                .args([
                    "--kill-after=1s",
                    "10s",
                    "cc",
                    "-shared",
                    "-fPIC",
                    "-Werror",
                ])
                .arg(format!(
                    "-DINPUT_CTX_SIZE={}",
                    core::mem::size_of::<InputContextAllocation>()
                ))
                .arg(root.join("tests/fixtures/input_posix_memalign_failure.c"))
                .arg("-o")
                .arg(&preload)
                .output()
                .expect("failed to launch cc for allocation-failure interposer");
            assert!(
                compile.status.success(),
                "failed to compile allocation-failure interposer:\n{}",
                String::from_utf8_lossy(&compile.stderr),
            );

            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let output = Command::new("/usr/bin/timeout")
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(executable)
                .args([
                    "--exact",
                    INPUT_ALLOC_FAILURE_CHILD_TEST,
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env(INPUT_ALLOC_FAILURE_CHILD_ENV, "1")
                .env("LD_PRELOAD", &preload)
                .env("LC_ALL", "C")
                .current_dir(&run_root)
                .output()
                .expect("failed to launch allocation-failure child");
            let log_path = std::fs::read_dir(&run_root)
                .expect("failed to inspect allocation-failure test directory")
                .map(|entry| {
                    entry
                        .expect("failed to inspect allocation-failure artifact")
                        .path()
                })
                .find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("tmux-input-allocation-"))
                })
                .expect("allocation failure did not produce a fatal log");
            let fatal_log =
                std::fs::read_to_string(log_path).expect("failed to read allocation fatal log");
            assert!(
                output.status.code() == Some(1),
                "allocation failure was not fatal: {}\n{fatal_log}",
                output.status,
            );
            let expected = format!(
                "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                core::mem::size_of::<InputContextAllocation>(),
            );
            assert!(
                fatal_log.contains(&expected),
                "allocation failure did not preserve errno and fatal text:\n{fatal_log}",
            );
            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean allocation-failure test directory");
        }

        #[test]
        fn input_ctx_allocation_failure_child() {
            if std::env::var_os(INPUT_ALLOC_FAILURE_CHILD_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"input-allocation".as_ptr());
            }
            let core = Box::new(CoreState::new());
            // The injected first allocation must fail before any event backend is touched.
            let input = unsafe {
                input_init(
                    core.handle(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            unsafe { input_free(input) };
            panic!("input_init returned after injected posix_memalign failure");
        }
    }

    mod pending {
        use std::path::Path;
        use std::process::Command;

        use crate::app::core::CoreState;
        use crate::app::tmux::global_options;
        use crate::config::options::{
            options_create, options_default, options_free, options_search,
        };
        use crate::terminal::screen::{screen, screen_free, screen_init};

        use super::super::{
            input_ctx, input_free, input_ground, input_init, input_parse_screen, input_pending,
        };

        const CHILD_ENV: &str = "SOMA_WP8_PENDING_PARSER_CHILD";
        const PRESERVE_TEST: &str = "terminal::input::tests::pending::pending_bytes_preserve_split_escape_osc_and_truncated_utf8";
        const BORROW_TEST: &str =
            "terminal::input::tests::pending::capture_pending_borrows_the_parser_owned_prefix";

        struct ParserFixture {
            context: *mut input_ctx,
            screen: screen,
            _core: Box<CoreState>,
        }

        impl ParserFixture {
            unsafe fn new() -> Self {
                assert!(unsafe { global_options.is_null() });
                unsafe {
                    global_options = options_create(core::ptr::null_mut());
                    let entry = options_search(c"extended-keys".as_ptr());
                    assert!(!entry.is_null());
                    assert!(!options_default(global_options, entry).is_null());
                }

                let mut screen = unsafe { core::mem::zeroed() };
                unsafe { screen_init(&mut screen, 80, 24, 0) };
                let core = Box::new(CoreState::new());
                let context = unsafe { parser(core.handle()) };
                Self {
                    context,
                    screen,
                    _core: core,
                }
            }

            unsafe fn parse(&mut self, bytes: &[u8]) {
                unsafe {
                    input_parse_screen(
                        self.context,
                        &mut self.screen,
                        None,
                        core::ptr::null_mut(),
                        bytes.as_ptr(),
                        bytes.len(),
                    )
                };
            }
        }

        impl Drop for ParserFixture {
            fn drop(&mut self) {
                unsafe {
                    input_free(self.context);
                    screen_free(&mut self.screen);
                    options_free(global_options);
                    global_options = core::ptr::null_mut();
                }
            }
        }

        fn run_isolated(test: &str) -> bool {
            if std::env::var_os(CHILD_ENV).is_some() {
                return false;
            }

            let root = Path::new(env!("CARGO_MANIFEST_DIR"));
            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let status = Command::new("/usr/bin/timeout")
                .args([
                    "--signal=TERM",
                    "--kill-after=1s",
                    "5s",
                    "/usr/bin/bwrap",
                    "--unshare-all",
                    "--die-with-parent",
                    "--new-session",
                    "--ro-bind",
                    "/",
                    "/",
                    "--tmpfs",
                    "/tmp",
                    "--proc",
                    "/proc",
                    "--dev",
                    "/dev",
                    "--clearenv",
                    "--setenv",
                    "PATH",
                    "/bin:/usr/bin",
                    "--setenv",
                    CHILD_ENV,
                    "1",
                    "--chdir",
                ])
                .arg(root)
                .arg(executable)
                .args(["--exact", test, "--nocapture", "--test-threads=1"])
                .status()
                .expect("failed to launch isolated pending-parser child");
            assert!(
                status.success(),
                "isolated pending-parser child failed: {status}"
            );
            true
        }

        unsafe fn parser(core: crate::app::core::CoreHandle) -> *mut input_ctx {
            input_init(
                core,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            )
        }

        unsafe fn pending(context: *mut input_ctx) -> Vec<u8> {
            input_pending(&*context).to_vec()
        }

        #[test]
        fn pending_bytes_preserve_split_escape_osc_and_truncated_utf8() {
            if run_isolated(PRESERVE_TEST) {
                return;
            }
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();

            {
                let mut fixture = unsafe { ParserFixture::new() };
                let context = fixture.context;
                unsafe { fixture.parse(b"\x1b") };
                assert_eq!(unsafe { pending(context) }, b"\x1b");
                unsafe { fixture.parse(b"[31") };
                assert_eq!(unsafe { pending(context) }, b"\x1b[31");
                unsafe { input_ground(context) };
                assert!(unsafe { pending(context) }.is_empty());
            }

            {
                let mut fixture = unsafe { ParserFixture::new() };
                let context = fixture.context;
                unsafe { fixture.parse(b"\x1b]0;") };
                unsafe { fixture.parse(b"split title") };
                assert_eq!(unsafe { pending(context) }, b"\x1b]0;split title");
                unsafe { input_ground(context) };
                assert!(unsafe { pending(context) }.is_empty());
            }

            let mut fixture = unsafe { ParserFixture::new() };
            let context = fixture.context;
            unsafe { fixture.parse(b"\xf0") };
            unsafe { fixture.parse(b"\x9f") };
            assert!(unsafe { pending(context) }.is_empty());
            assert_ne!(unsafe { (*context).utf8started }, 0);
            unsafe { input_ground(context) };
            assert!(unsafe { pending(context) }.is_empty());
        }

        #[test]
        fn capture_pending_borrows_the_parser_owned_prefix() {
            if run_isolated(BORROW_TEST) {
                return;
            }
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let mut fixture = unsafe { ParserFixture::new() };
            let context = fixture.context;
            unsafe { fixture.parse(b"\x1b]52;c;truncated") };

            let first = unsafe { input_pending(&*context) };
            assert_eq!(first, b"\x1b]52;c;truncated");
            assert_eq!(first.as_ptr(), unsafe { input_pending(&*context) }.as_ptr());
        }
    }

    mod reply {
        //! What the parser answers with, and when it is allowed to say it.
        //!
        //! A reply used to be a `char *` from `xvasprintf` that `input_reply` either
        //! wrote to the pane or parked on a queued request until the requests ahead of
        //! it were answered. The native builder has to keep both halves of that: the
        //! exact bytes of every fixed escape sequence, and the order and ownership of a
        //! deferred one.
        //!
        //! The cases drive a real parser whose replies are captured instead of written
        //! to a pane, which is the same context popups already parse in. Allocation
        //! failure ends the process, so it goes through the shared
        //! [`crate::platform::alloc_failure_harness`] rather than being observed here.

        use crate::app::core::CoreState;
        use crate::app::log::{log_add_level, log_open};
        use crate::app::server::tests::message::MessageLog;
        use crate::app::tmux::global_options;
        use crate::config::options::{options_default, options_search};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root,
            run_child,
        };
        use crate::terminal::screen::{screen, screen_free, screen_init};

        use super::super::{
            colour_join_rgb, getversion, input_ctx, input_end_type, input_free, input_init_bytes,
            input_make_request, input_osc_colour_reply, input_parse_screen, input_reply,
            input_request_timer_callback, input_request_type, input_take_replies,
        };

        /// A parser with no pane, whose replies stay in the context so a case can read
        /// exactly what the terminal would have received.
        struct ReplyFixture {
            context: *mut input_ctx,
            screen: screen,
            core: Box<CoreState>,
            /// Exclusive use of the process-wide server options every screen reads.
            _options: MessageLog,
        }

        impl ReplyFixture {
            unsafe fn new() -> Self {
                let options = MessageLog::new(1000, 0);
                let entry = options_search(c"extended-keys".as_ptr());
                assert!(!entry.is_null(), "extended-keys is not a known option");
                assert!(!options_default(global_options, entry).is_null());

                let mut screen = core::mem::zeroed();
                screen_init(&mut screen, 80, 24, 0);
                let core = Box::new(CoreState::new());
                let context = input_init_bytes(
                    core.handle(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                );
                Self {
                    context,
                    screen,
                    core,
                    _options: options,
                }
            }

            unsafe fn parse(&mut self, bytes: &[u8]) {
                input_parse_screen(
                    self.context,
                    &mut self.screen,
                    None,
                    core::ptr::null_mut(),
                    bytes.as_ptr(),
                    bytes.len(),
                );
            }

            /// The bytes written back so far, and clears them for the next step.
            unsafe fn replies(&mut self) -> Vec<u8> {
                input_take_replies(self.context)
            }

            unsafe fn free(self) {
                let ReplyFixture {
                    context,
                    mut screen,
                    core,
                    _options,
                } = self;
                input_free(context);
                screen_free(&mut screen);
                assert_eq!(core.handle().input_context_count(), 0);
                assert_eq!(core.handle().deadline_count(), 0);
            }
        }

        #[test]
        fn every_immediate_reply_keeps_its_fixed_escape_sequence() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = unsafe { ReplyFixture::new() };

            let mut version = b"\x1BP>|tmux ".to_vec();
            version
                .extend_from_slice(unsafe { core::ffi::CStr::from_ptr(getversion()) }.to_bytes());
            version.extend_from_slice(b"\x1B\\");

            for (request, expected) in [
                // Primary and secondary device attributes: fixed literals.
                (&b"\x1B[c"[..], &b"\x1B[?1;2c"[..]),
                (&b"\x1B[>c"[..], &b"\x1B[>84;0;0c"[..]),
                // Device status: literal, then the one-based cursor position.
                (&b"\x1B[5n"[..], &b"\x1B[0n"[..]),
                (&b"\x1B[6n"[..], &b"\x1B[1;1R"[..]),
                // DECRQM for insert mode, which this screen does not have set.
                (&b"\x1B[4$p"[..], &b"\x1B[4;2$y"[..]),
                // Window operations report the screen in cells.
                (&b"\x1B[18t"[..], &b"\x1B[8;24;80t"[..]),
                (&b"\x1B[19t"[..], &b"\x1B[9;24;80t"[..]),
                // XTVERSION embeds a C string.
                (&b"\x1B[>q"[..], &version[..]),
                // DECRQSS: too short to be a cursor style request, then one that is,
                // for the cursor style set just before it.
                (&b"\x1BP$qm\x1B\\"[..], &b"\x1BP0$r\x1B\\"[..]),
                (&b"\x1B[2 q\x1BP$q q\x1B\\"[..], &b"\x1BP1$r q2 q\x1B\\"[..]),
            ] {
                unsafe { fixture.parse(request) };
                assert_eq!(
                    unsafe { fixture.replies() },
                    expected.to_vec(),
                    "unexpected reply to {request:?}",
                );
            }

            unsafe { fixture.free() };
        }

        /// The OSC colour replies are the only ones with a repeated hexadecimal
        /// conversion and an optional palette index, and they are reached from a client
        /// answer rather than from the byte stream.
        #[test]
        fn osc_colour_replies_keep_their_hex_and_terminator() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = unsafe { ReplyFixture::new() };
            let colour = unsafe { colour_join_rgb(0x0a, 0xb0, 0xff) };

            unsafe {
                input_osc_colour_reply(
                    fixture.context,
                    0,
                    4,
                    3,
                    colour,
                    input_end_type::INPUT_END_ST,
                );
            }
            assert_eq!(
                unsafe { fixture.replies() },
                b"\x1B]4;3;rgb:0a0a/b0b0/ffff\x1B\\".to_vec(),
            );

            unsafe {
                input_osc_colour_reply(
                    fixture.context,
                    0,
                    11,
                    -1,
                    colour,
                    input_end_type::INPUT_END_BEL,
                );
            }
            assert_eq!(
                unsafe { fixture.replies() },
                b"\x1B]11;rgb:0a0a/b0b0/ffff\x07".to_vec(),
            );

            unsafe { fixture.free() };
        }

        #[test]
        fn replies_wait_behind_an_outstanding_request_and_drain_in_order() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = unsafe { ReplyFixture::new() };

            // A palette request the terminal has not answered yet. Everything replied
            // to after it has to wait, or it would overtake that answer.
            let outstanding = unsafe {
                input_make_request(fixture.context, input_request_type::INPUT_REQUEST_PALETTE)
            };
            unsafe {
                fixture.parse(b"\x1B[c");
                fixture.parse(b"\x1B[5n");
            }
            assert_eq!(unsafe { (*fixture.context).request_count }, 3);
            assert!(
                unsafe { fixture.replies() }.is_empty(),
                "a reply overtook the outstanding request",
            );

            // Time out every request, which is what releases the queued replies when
            // the terminal never answers.
            let mut request = unsafe { (*fixture.context).requests.tqh_first };
            while !request.is_null() {
                unsafe {
                    (*request).t = 0;
                    request = (*request).entry.tqe_next;
                }
            }
            unsafe {
                input_request_timer_callback(0, 0, fixture.context.cast());
            }

            assert_eq!(
                unsafe { fixture.replies() },
                b"\x1B[?1;2c\x1B[0n".to_vec(),
                "queued replies left in the wrong order",
            );
            assert_eq!(unsafe { (*fixture.context).request_count }, 0);
            assert!(unsafe { (*fixture.context).requests.tqh_first }.is_null());
            let _ = outstanding;

            unsafe { fixture.free() };
        }

        #[test]
        fn a_parser_that_goes_away_releases_the_replies_it_was_holding() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build test runtime");
            let _entered = runtime.enter();
            let mut fixture = unsafe { ReplyFixture::new() };

            unsafe {
                input_make_request(fixture.context, input_request_type::INPUT_REQUEST_PALETTE)
            };
            unsafe { fixture.parse(b"\x1B[c") };
            assert_eq!(unsafe { (*fixture.context).request_count }, 2);
            assert!(unsafe { fixture.replies() }.is_empty());

            // The queued reply is never sent, and its owner ends with the parser.
            unsafe { fixture.free() };
        }

        /// Bytes the child's reply carries. The length is odd and unusual so no
        /// unrelated allocation in the child matches a reservation under test.
        const REPLY_SIZE: usize = 6143;

        const CHILD_ENV: &str = "SOMA_INPUT_REPLY_ALLOC_FAILURE_CHILD";
        const CHILD_TEST: &str = "terminal::input::tests::reply::allocation_failure_child";
        const LOG_PREFIX: &str = "tmux-input-reply-allocation-";
        const PROCEEDED: &str = "proceeded";

        /// Building the reply is the first of the two allocations that replaced
        /// `xvasprintf`, and it reports what `xvasprintf` reported.
        #[test]
        fn reply_allocation_failure_exits_like_fatal() {
            prove_fatal("input-reply", REPLY_SIZE);
        }

        /// The second: the assembled bytes are copied into the NUL-terminated buffer
        /// the reply goes on to own.
        #[test]
        fn reply_nul_buffer_allocation_failure_exits_like_fatal() {
            prove_fatal("input-reply-nul", REPLY_SIZE + 1);
        }

        /// Negative control: the same child and the same payload with only the refused
        /// reservation removed, so the fatal exits above are attributable to the
        /// injected failure rather than to the payload or the harness.
        #[test]
        fn replying_succeeds_without_the_injected_failure() {
            let run_root = new_run_root("input-reply-control");

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, REPLY_SIZE, None);
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(0),
                "control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            assert!(
                !log.contains("fatal:"),
                "control child reported a fatal without an injected failure:\n{log}",
            );
            assert!(
                run_root.join(PROCEEDED).is_file(),
                "control child never sent its reply",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean the reply allocation directory");
        }

        fn prove_fatal(case: &str, fail_size: usize) {
            let run_root = new_run_root(case);
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, CHILD_ENV, CHILD_TEST, fail_size, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output.status.code(),
                Some(1),
                "{case} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let child_stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !child_stderr.contains("memory allocation of"),
                "{case} aborted in the allocator instead of exiting like fatal:\n{child_stderr}",
            );
            assert_timestamped_fatal(&log, "fatal: Cannot allocate memory: xvasprintf");
            assert!(
                !run_root.join(PROCEEDED).exists(),
                "{case} sent a reply after a refused allocation",
            );

            std::fs::remove_dir_all(&run_root)
                .expect("failed to clean the reply allocation directory");
        }

        /// The child answers one parser with a single large reply, which is the
        /// shortest path through both reply allocations.
        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            // `fatal` reports to the log file rather than to a standard stream.
            unsafe {
                log_add_level();
                log_open(c"input-reply-allocation".as_ptr());
            }

            let core = Box::new(CoreState::new());
            let context = unsafe {
                input_init_bytes(
                    core.handle(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                )
            };

            // The payload is built with spare capacity, before arming, so neither its
            // own buffer nor its length can be confused with the reservations under
            // test.
            let mut payload = Vec::with_capacity(2 * REPLY_SIZE);
            payload.resize(REPLY_SIZE, b'x');

            arm_interposer();
            unsafe { input_reply(context, false, |reply| reply.bytes(&payload)) };

            assert_eq!(
                unsafe { input_take_replies(context) },
                payload,
                "the reply did not reach the parser's sink",
            );
            std::fs::write(PROCEEDED, b"1").expect("failed to record reply allocation progress");
        }
    }

    mod deadline_tests {
        use super::super::*;
        use crate::app::core::CoreState;
        use crate::terminal::screen_write::screen_write_cline;

        unsafe fn parser(core: CoreHandle) -> *mut input_ctx {
            input_init(
                core,
                ::core::ptr::null_mut(),
                ::core::ptr::null_mut(),
                ::core::ptr::null_mut(),
            )
        }

        #[test]
        fn parser_deadlines_rearm_cancel_and_drop_immediately() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let context = unsafe { parser(handle) };
            let state = unsafe { input_deadline_state(context) };
            let owner = DeadlineOwner::Input(state.owner);

            unsafe {
                input_arm_deadline(
                    context,
                    DeadlineKind::InputGround,
                    Instant::now() + Duration::from_secs(5),
                );
            }
            assert_eq!(unsafe { handle.input_context_count() }, 1);
            assert_eq!(unsafe { handle.deadline_count() }, 1);
            assert!(unsafe { handle.is_armed(owner, DeadlineKind::InputGround) });

            unsafe {
                input_arm_deadline(
                    context,
                    DeadlineKind::InputGround,
                    Instant::now() + Duration::from_secs(6),
                );
            }
            assert_eq!(
                unsafe { handle.deadline_count() },
                1,
                "rearm inserted a stale record"
            );

            unsafe { input_cancel_deadline(context, DeadlineKind::InputGround) };
            assert_eq!(unsafe { handle.deadline_count() }, 0);

            unsafe {
                input_arm_deadline(
                    context,
                    DeadlineKind::InputGround,
                    Instant::now() + Duration::from_secs(5),
                );
                input_arm_deadline(
                    context,
                    DeadlineKind::InputRequest,
                    Instant::now() + Duration::from_micros(100_000),
                );
            }
            assert_eq!(unsafe { handle.deadline_count() }, 2);

            unsafe { input_free(context) };
            assert_eq!(unsafe { handle.input_context_count() }, 0);
            assert_eq!(
                unsafe { handle.deadline_count() },
                0,
                "parser drop retained driver deadlines"
            );
            drop(entered);
        }

        #[test]
        fn pane_popup_and_copy_parsers_have_distinct_owners_and_orders() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let pane = unsafe { parser(handle) };
            let popup = unsafe { parser(handle) };
            let copy = unsafe { parser(handle) };
            let pane_state = unsafe { input_deadline_state(pane) };
            let popup_state = unsafe { input_deadline_state(popup) };
            let copy_state = unsafe { input_deadline_state(copy) };

            assert_ne!(pane_state.owner, popup_state.owner);
            assert_ne!(pane_state.owner, copy_state.owner);
            assert_ne!(popup_state.owner, copy_state.owner);
            assert_ne!(pane_state.ground_order, popup_state.ground_order);
            assert_ne!(popup_state.ground_order, copy_state.ground_order);
            assert_ne!(pane_state.request_order, popup_state.request_order);
            assert_ne!(popup_state.request_order, copy_state.request_order);
            assert_eq!(unsafe { handle.input_context_count() }, 3);

            unsafe {
                input_free(pane);
                input_free(popup);
                input_free(copy);
            }
            assert_eq!(unsafe { handle.input_context_count() }, 0);
            drop(entered);
        }

        #[test]
        fn partial_sequence_timeout_resets_the_live_parser() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let context = unsafe { parser(handle) };
            let mut target = unsafe { ::core::mem::MaybeUninit::<screen>::zeroed().assume_init() };
            let mut line =
                unsafe { ::core::mem::MaybeUninit::<screen_write_cline>::zeroed().assume_init() };
            let mut item =
                unsafe { ::core::mem::MaybeUninit::<screen_write_citem>::zeroed().assume_init() };
            target.write_list = &raw mut line;
            unsafe {
                (*context).ctx.s = &raw mut target;
                (*context).ctx.item = &raw mut item;
            }
            let partial = b"\x1b]0;partial";

            unsafe { input_parse(context, partial.as_ptr(), partial.len()) };
            assert_ne!(unsafe { (*context).state }, &raw const input_state_ground);
            assert_eq!(unsafe { handle.deadline_count() }, 1);

            let due = unsafe { handle.pop_due_for_test(Instant::now() + Duration::from_secs(6)) }
                .expect("ground deadline was not due");
            unsafe { input_handle_deadline(handle, due) };

            assert_eq!(unsafe { (*context).state }, &raw const input_state_ground);
            assert_eq!(
                unsafe { handle.deadline_count() },
                0,
                "ground timeout remained armed"
            );
            unsafe { input_free(context) };
            drop(entered);
        }

        #[test]
        fn stale_deadline_cannot_reach_a_freed_parser() {
            let runtime =
                crate::runtime::build_current_thread().expect("failed to build test runtime");
            let entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let handle = core.handle();
            let context = unsafe { parser(handle) };

            unsafe {
                input_arm_deadline(context, DeadlineKind::InputGround, Instant::now());
            }
            let due = unsafe { handle.pop_due_for_test(Instant::now() + Duration::from_secs(1)) }
                .expect("ground deadline was not due");
            unsafe { input_free(context) };

            unsafe { input_handle_deadline(handle, due) };
            assert_eq!(unsafe { handle.input_context_count() }, 0);
            assert_eq!(unsafe { handle.deadline_count() }, 0);
            drop(entered);
        }
    }
}
unsafe extern "C" fn input_report_current_theme(mut ictx: *mut input_ctx) {
    let mut wp: *mut window_pane = (*ictx).wp;
    if !wp.is_null() {
        (*wp).last_theme = window_pane_get_theme(wp);
        (*wp).flags &= !PANE_THEMECHANGED;
        match (*wp).last_theme {
            client_theme::THEME_DARK => {
                log_debug(
                    b"%s: %%%u dark theme\0".as_ptr() as *const ::core::ffi::c_char,
                    b"input_report_current_theme\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id.get(),
                );
                input_reply(ictx, false, |reply| reply.bytes(b"\x1B[?997;1n"));
            }
            client_theme::THEME_LIGHT => {
                log_debug(
                    b"%s: %%%u light theme\0".as_ptr() as *const ::core::ffi::c_char,
                    b"input_report_current_theme\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id.get(),
                );
                input_reply(ictx, false, |reply| reply.bytes(b"\x1B[?997;2n"));
            }
            client_theme::THEME_UNKNOWN => {
                log_debug(
                    b"%s: %%%u unknown theme\0".as_ptr() as *const ::core::ffi::c_char,
                    b"input_report_current_theme\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id.get(),
                );
            }
            _ => {}
        }
    }
}
