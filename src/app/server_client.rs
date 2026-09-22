use crate::app::core::{CoreHandle, DeferredFree};
use crate::app::file::{
    file_fire_done, file_keys, file_pending_bytes, file_print_fmt, file_read_data, file_read_done,
    file_write_done, file_write_ready,
};
use crate::command::cmd_find::cmd_find_from_client;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::command::cmd_queue::cmdq_get_command;
use crate::command::cmd_queue::{cmdq_append, cmdq_error_fmt, cmdq_get_client};
use crate::config::cfg::cfg_client;
use crate::config::key_bindings::{
    key_bindings_dispatch, key_bindings_get, key_bindings_get_table, key_bindings_unref_table,
};
use crate::environment::{self as environment, EnvironmentValue, environ};
use crate::format::{
    format_create, format_create_no_jobs, format_defaults, format_expand, format_expand_time,
    format_free, format_lost_client,
};
pub use crate::ipc::imsg::imsg;
use crate::mux::model::{ClientKey, FileScope};
pub use crate::mux::session::{options, session};
use crate::mux::session::{session_find_by_id, session_theme_changed, session_update_activity};
use crate::mux::window::{
    all_window_panes, window_get_active_at, window_pane_clear_resizes, window_pane_contains,
    window_pane_drain_input, window_pane_find_by_id, window_pane_get_new_data,
    window_pane_get_pane_lines, window_pane_get_pane_status, window_pane_has_prompt,
    window_pane_input_len, window_pane_is_floating, window_pane_is_visible, window_pane_key,
    window_pane_paste, window_pane_scrollbar_overlay, window_pane_scrollbar_overlay_visible,
    window_pane_scrollbar_reserve, window_pane_scrollbar_show, window_pane_scrollbar_start_timer,
    window_pane_scrollbar_visible, window_pane_send_resize, window_pane_send_theme_update,
    window_pane_set_read_enabled, window_pane_status_get_range, window_pane_tree_RB_MINMAX,
    window_pane_tree_RB_NEXT, window_redraw_active_switch, window_set_active_pane,
    window_update_focus, windows_RB_MINMAX, windows_RB_NEXT, winlink_find_by_index,
};
pub use crate::mux::window::{
    menu_data, pane_lines, visible_range, visible_ranges, window, window_mode, window_mode_entry,
    window_pane, window_pane_offset, window_pane_resize, window_pane_resizes, windows, winlink,
};
use crate::mux::{PaneId, SessionId};
use crate::platform::opaque::{OpaqueBox, OpaqueCString};
pub use crate::process::proc::{msgtype, tmuxpeer, tmuxproc};
use crate::process::proc::{proc_add_peer, proc_kill_peer, proc_remove_peer, proc_send};
use crate::runtime::buffer::Buffer;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::io::{ModelLink, UnregisteredResource};
use crate::runtime::witness::Descriptor;
use crate::terminal::screen::screen_mode_to_string;
pub use crate::terminal::screen::{progress_bar, screen};
pub use crate::terminal::style::{format_tree, style_range, style_range_type};
pub use crate::terminal::tty::tty;
use crate::terminal::tty::{
    tty_block_maybe, tty_close, tty_cursor, tty_drive, tty_free, tty_handle_deadline, tty_init,
    tty_invalidate, tty_margin_off, tty_open, tty_output_len, tty_region_off, tty_repeat_requests,
    tty_reset, tty_resize, tty_send_requests, tty_set_path, tty_set_progress_bar, tty_set_title,
    tty_start_tty, tty_stop_tty, tty_submit_output, tty_sync_end, tty_update_client_offset,
    tty_update_mode, tty_window_offset,
};
use crate::terminal::tty_driver::{TtyDriverEvent, TtyTerminalCause};
pub use crate::ui::prompt::prompt_key_result;
pub use crate::ui::status::status_line;
use crate::ui::status::{
    status_at_line, status_free, status_get_range, status_handle_deadline, status_init,
    status_line_size, status_message_clear, status_prompt_clear, status_prompt_cursor,
    status_timer_start,
};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::Duration;
use tokio::time::Instant;

pub use crate::command::arguments::args;
pub use crate::command::arguments::cmd_list;
use crate::command::arguments::{args_free_values, args_from_vector, args_value};
pub use crate::command::cmd::cmd_retval;
use crate::command::cmd::{cmd_list_all_have, cmd_list_free};
use crate::command::cmd_parse::{
    cmd_parse_from_arguments, cmd_parse_input, cmd_parse_result, cmd_parse_status,
};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::command::cmd_queue::cmdq_list;
pub use crate::config::key_bindings::{key_binding, key_table};
pub use crate::control::control_state;
pub use crate::terminal::input::input_request;
use crate::terminal::input::{input_cancel_requests, input_handle_deadline};
pub use crate::terminal::tty::tty_code_code;
pub use crate::ui::prompt::prompt;
pub use crate::ui::screen_redraw::redraw_scene;

pub use crate::config::options::options_entry;

use crate::app::server::clients as server_clients;
use crate::app::server_fn::{server_redraw_client, server_status_client};
use crate::control::{
    control_all_done, control_discard, control_discard_all, control_pane_offset, control_ready,
    control_reset_offsets, control_start, control_stop, control_write_fmt,
};
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_client, event_payload_set_int, event_payload_set_pane,
    event_payload_set_session, event_payload_set_target, event_payload_set_uint,
    event_payload_set_window,
};
use crate::events::{events_fire, events_fire_client};
use crate::mux::window::window_pane_prompt_key;
use crate::terminal::tty_term::tty_term_has;
use crate::ui::menu::menu_key;
use crate::ui::screen_redraw::{
    redraw_free_scene, redraw_pane, redraw_pane_scrollbar, redraw_screen,
};
use crate::ui::status::status_prompt_key;
use crate::ui::window_copy::window_copy_add;

pub use crate::command::cmd_queue::cmdq_state;

unsafe extern "C" {
    unsafe fn imsg_get_fd(_: *mut imsg) -> ::core::ffi::c_int;
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xreallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn xrecallocarray(
        _: *mut ::core::ffi::c_void,
        _: size_t,
        _: size_t,
        _: size_t,
    ) -> *mut ::core::ffi::c_void;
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
    static mut global_s_options: *mut options;
    unsafe fn checkshell(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn setblocking(_: ::core::ffi::c_int, _: ::core::ffi::c_int);
    unsafe fn find_home() -> *const ::core::ffi::c_char;
    static mut cfg_finished: ::core::ffi::c_int;
    unsafe fn start_cfg();
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn options_get_command(_: *mut options, _: *const ::core::ffi::c_char) -> *mut cmd_list;
    unsafe fn options_set_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_longlong,
    ) -> *mut options_entry;
    unsafe fn tty_term_free_list(_: *mut *mut ::core::ffi::c_char, _: u_int);
    unsafe fn tty_get_features(_: ::core::ffi::c_int) -> *const ::core::ffi::c_char;
    unsafe fn cmd_find_from_mouse(
        _: *mut cmd_find_state,
        _: *mut mouse_event,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_unpack_argv(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: ::core::ffi::c_int,
        _: *mut *mut *mut ::core::ffi::c_char,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_free_argv(_: ::core::ffi::c_int, _: *mut *mut ::core::ffi::c_char);
    unsafe fn cmdq_new() -> *mut cmdq_list;
    unsafe fn cmdq_free(_: *mut cmdq_list);
    unsafe fn cmdq_get_error(_: *const ::core::ffi::c_char) -> *mut cmdq_item;
    unsafe fn cmdq_insert_after(_: *mut cmdq_item, _: *mut cmdq_item) -> *mut cmdq_item;
    unsafe fn key_string_lookup_key(
        _: key_code,
        _: ::core::ffi::c_int,
    ) -> *const ::core::ffi::c_char;
    unsafe fn alerts_check_session(_: *mut session);
    static mut server_proc: *mut tmuxproc;
    static mut current_time: time_t;
    unsafe fn server_update_socket();
    unsafe fn server_redraw_window_borders(_: *mut window);
    unsafe fn server_status_window(_: *mut window);
    unsafe fn server_kill_pane(_: *mut window_pane);
    unsafe fn server_destroy_pane(_: *mut window_pane, _: ::core::ffi::c_int);
    unsafe fn server_check_unattached();
    unsafe fn prompt_free(_: *mut prompt);
    unsafe fn resize_window(
        _: *mut window,
        _: u_int,
        _: u_int,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    );
    unsafe fn recalculate_size(_: *mut window, _: ::core::ffi::c_int);
    unsafe fn recalculate_sizes();
    unsafe fn colour_totheme(_: ::core::ffi::c_int) -> client_theme;
    unsafe fn colour_fromstring(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn colour_theme_option(_: u_int, _: client_theme) -> *const ::core::ffi::c_char;
    unsafe fn colour_theme_terminal_colour(_: u_int) -> ::core::ffi::c_int;
    unsafe fn window_pane_set_mode(
        _: *mut window_pane,
        _: *mut window_pane,
        _: *const window_mode,
        _: *mut cmdq_item,
        _: *mut cmd_find_state,
        _: *mut args,
    ) -> ::core::ffi::c_int;
    unsafe fn window_position_is_visible(_: *mut visible_ranges, _: u_int) -> ::core::ffi::c_int;
    unsafe fn window_visible_ranges(
        _: *mut window_pane,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
        _: u_int,
        _: *mut visible_ranges,
    ) -> *mut visible_ranges;
    static window_view_mode: window_mode;
    unsafe fn check_window_name(_: *mut window);
    unsafe fn utf8_stravisx(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        _: size_t,
        _: ::core::ffi::c_int,
    ) -> size_t;
    unsafe fn utf8_sanitize(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn log_get_level() -> ::core::ffi::c_int;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn menu_close(_: *mut window);
    unsafe fn menu_screen(_: *mut menu_data) -> *mut screen;
    unsafe fn menu_get_cursor(_: *mut menu_data, _: *mut u_int, _: *mut u_int);
}
pub use crate::platform::libc_bindings::{
    __suseconds_t, __time_t, pid_t, size_t, ssize_t, time_t, timeval, u_int, uint32_t, uint64_t,
};
use crate::platform::libc_bindings::{
    access, free, gettimeofday, isatty, memcpy, sscanf, strchr, strcmp, strlcat, strlen, strsep,
    ttyname,
};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct msg_command {
    pub argc: ::core::ffi::c_int,
}
#[repr(C)]
pub struct client {
    pub name: *const ::core::ffi::c_char,
    pub peer: *mut tmuxpeer,
    pub user: *const ::core::ffi::c_char,
    pub queue: *mut cmdq_list,
    pub control_state: *mut control_state,
    pub pause_age: u_int,
    pub pid: pid_t,
    /// The TTY root's descriptor, aliased for the terminal code that still
    /// asks the client for it. This is a borrow and never an owner: it is set
    /// once the resource table has taken stdin, and cleared when that resource
    /// closes.
    pub fd: ::core::ffi::c_int,
    pub(crate) identified: OpaqueBox<IdentifiedDescriptors>,
    pub retval: ::core::ffi::c_int,
    pub creation_time: timeval,
    pub activity_time: timeval,
    pub last_activity_time: timeval,
    pub environ: *mut environ,
    pub title: *mut ::core::ffi::c_char,
    pub path: *mut ::core::ffi::c_char,
    pub cwd: *const ::core::ffi::c_char,
    pub progress_bar: progress_bar,
    pub term_name: *mut ::core::ffi::c_char,
    pub term_features: ::core::ffi::c_int,
    pub term_nofeatures: ::core::ffi::c_int,
    pub term_type: *mut ::core::ffi::c_char,
    pub term_caps: *mut *mut ::core::ffi::c_char,
    pub term_ncaps: u_int,
    pub ttyname: *mut ::core::ffi::c_char,
    pub tty: tty,
    pub written: size_t,
    pub discarded: size_t,
    pub redraw: size_t,
    pub redraw_scene: *mut redraw_scene,
    pub(crate) repeat_deadline_order: Option<DeadlineDispatchOrder>,
    pub(crate) click_deadline_order: Option<DeadlineDispatchOrder>,
    pub click_loc: ::core::ffi::c_int,
    pub click_wp: ::core::ffi::c_int,
    pub(crate) exit_deadline_order: Option<DeadlineDispatchOrder>,
    pub click_button: u_int,
    pub click_event: mouse_event,
    pub status: status_line,
    pub(crate) status_deadline_order: Option<DeadlineDispatchOrder>,
    pub(crate) format_cycle_deadline_order: Option<DeadlineDispatchOrder>,
    pub theme: client_theme,
    pub input_requests: input_requests,
    pub flags: uint64_t,
    pub exit_type: C2Rust_Unnamed_34,
    pub exit_msgtype: msgtype,
    pub exit_session: *mut ::core::ffi::c_char,
    pub exit_message: *mut ::core::ffi::c_char,
    pub keytable: *mut key_table,
    pub last_key: key_code,
    pub paste_time: time_t,
    pub message_ignore_keys: ::core::ffi::c_int,
    pub message_ignore_styles: ::core::ffi::c_int,
    /// The status-line message this client is showing, owned here for as long
    /// as it is shown. `None` is "no message", which is what the status line
    /// tests before drawing; a message that happens to be empty is still a
    /// message, so it is `Some` with empty contents.
    ///
    /// This struct is still reached through generated `extern` declarations, so
    /// the owner is declared as the single pointer C had; see
    /// [`crate::ui::status::status_message_set`].
    pub(crate) message_string: Option<OpaqueCString>,
    pub(crate) message_deadline_order: Option<DeadlineDispatchOrder>,
    pub prompt: *mut prompt,
    pub session: *mut session,
    pub last_session: *mut session,
    pub references: ::core::ffi::c_int,
    pub theme_colours: [::core::ffi::c_int; 10],
    pub pan_window: *mut ::core::ffi::c_void,
    pub pan_ox: u_int,
    pub pan_oy: u_int,
    pub overlay_check: overlay_check_cb,
    pub overlay_mode: overlay_mode_cb,
    pub overlay_draw: overlay_draw_cb,
    pub overlay_key: overlay_key_cb,
    pub overlay_free: overlay_free_cb,
    pub overlay_resize: overlay_resize_cb,
    pub overlay_data: *mut ::core::ffi::c_void,
    pub(crate) overlay_deadline_order: Option<DeadlineDispatchOrder>,
    pub source_file_depth: u_int,
    pub clipboard_panes: *mut u_int,
    pub clipboard_npanes: u_int,
    pub entry: C2Rust_Unnamed_11,
    pub(crate) core_handle: Option<CoreHandle>,
    pub(crate) model_key: Option<ClientKey>,
    pub(crate) teardown_started: ::core::ffi::c_int,
}

/// stdin and stdout as identification handed them over.
///
/// A descriptor lives here from its `MSG_IDENTIFY_STDIN`/`STDOUT` message
/// until `MSG_IDENTIFY_DONE` passes it to the TTY resource or to a control
/// endpoint. A client that dies in between still owns what it was given, so
/// emptying a slot -- by handing it on, by replacing it, or by dropping the
/// client -- is the only thing that can close the descriptor in it.
#[derive(Default)]
pub(crate) struct IdentifiedDescriptors {
    pub(crate) stdin: Option<Descriptor<OwnedFd>>,
    pub(crate) stdout: Option<Descriptor<OwnedFd>>,
}

/// Reach the identified descriptors of a client held as a raw pointer.
///
/// The field is a heap handle, and stepping through it from a raw pointer has
/// to name the borrow it takes rather than let one appear implicitly.
///
/// # Safety
///
/// `c` must point at a live client, and the returned borrow must not outlive
/// it.
pub(crate) unsafe fn client_identified<'a>(c: *mut client) -> &'a mut IdentifiedDescriptors {
    let handle: &'a mut OpaqueBox<IdentifiedDescriptors> =
        &mut *std::ptr::addr_of_mut!((*c).identified);
    &mut **handle
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_11 {
    pub tqe_next: *mut client,
    pub tqe_prev: *mut *mut client,
}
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
#[derive(Copy, Clone)]
#[repr(C)]
pub struct key_event {
    pub client: *mut client,
    pub key: key_code,
    pub m: mouse_event,
    pub buf: *mut ::core::ffi::c_char,
    pub len: size_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct mouse_event {
    pub valid: ::core::ffi::c_int,
    pub ignore: ::core::ffi::c_int,
    pub key: key_code,
    pub statusat: ::core::ffi::c_int,
    pub statuslines: u_int,
    pub x: u_int,
    pub y: u_int,
    pub b: u_int,
    pub lx: u_int,
    pub ly: u_int,
    pub lb: u_int,
    pub ox: u_int,
    pub oy: u_int,
    pub s: ::core::ffi::c_int,
    pub w: ::core::ffi::c_int,
    pub wp: ::core::ffi::c_int,
    pub sgr_type: u_int,
    pub sgr_b: u_int,
}
use crate::config::key_string::key_code_special;
pub use crate::config::key_string::{key_code, key_code_type};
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
pub type overlay_check_cb = Option<
    unsafe extern "C" fn(
        *mut client,
        *mut ::core::ffi::c_void,
        u_int,
        u_int,
        u_int,
    ) -> *mut visible_ranges,
>;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct client_theme(pub ::core::ffi::c_uint);
impl client_theme {
    pub const THEME_UNKNOWN: Self = Self(0);
    pub const THEME_LIGHT: Self = Self(1);
    pub const THEME_DARK: Self = Self(2);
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
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct key_code_mouse_location(pub ::core::ffi::c_uint);
impl key_code_mouse_location {
    pub const KEYC_MOUSE_LOCATION_PANE: Self = Self(0);
    pub const KEYC_MOUSE_LOCATION_STATUS: Self = Self(1);
    pub const KEYC_MOUSE_LOCATION_STATUS_LEFT: Self = Self(2);
    pub const KEYC_MOUSE_LOCATION_STATUS_RIGHT: Self = Self(3);
    pub const KEYC_MOUSE_LOCATION_STATUS_DEFAULT: Self = Self(4);
    pub const KEYC_MOUSE_LOCATION_BORDER: Self = Self(5);
    pub const KEYC_MOUSE_LOCATION_SCROLLBAR_UP: Self = Self(6);
    pub const KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER: Self = Self(7);
    pub const KEYC_MOUSE_LOCATION_SCROLLBAR_DOWN: Self = Self(8);
    pub const KEYC_MOUSE_LOCATION_EMPTY: Self = Self(9);
    pub const KEYC_MOUSE_LOCATION_CONTROL0: Self = Self(10);
    pub const KEYC_MOUSE_LOCATION_CONTROL1: Self = Self(11);
    pub const KEYC_MOUSE_LOCATION_CONTROL2: Self = Self(12);
    pub const KEYC_MOUSE_LOCATION_CONTROL3: Self = Self(13);
    pub const KEYC_MOUSE_LOCATION_CONTROL4: Self = Self(14);
    pub const KEYC_MOUSE_LOCATION_CONTROL5: Self = Self(15);
    pub const KEYC_MOUSE_LOCATION_CONTROL6: Self = Self(16);
    pub const KEYC_MOUSE_LOCATION_CONTROL7: Self = Self(17);
    pub const KEYC_MOUSE_LOCATION_CONTROL8: Self = Self(18);
    pub const KEYC_MOUSE_LOCATION_CONTROL9: Self = Self(19);
    pub const KEYC_MOUSE_LOCATION_NOWHERE: Self = Self(20);
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{_PATH_BSHELL, _PATH_TTY, X_OK};
pub use crate::platform::libc_bindings::{
    EINTR, SIZE_MAX, STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO, UINT_MAX,
};
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub use crate::ipc::imsg::IMSG_HEADER_SIZE;
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NOSLASH, VIS_OCTAL};
pub const KEYC_META: ::core::ffi::c_ulonglong = 0x100000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_CTRL: ::core::ffi::c_ulonglong = 0x200000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_SHIFT: ::core::ffi::c_ulonglong = 0x400000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_SENT: ::core::ffi::c_ulonglong = 0x40000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_MODIFIERS: ::core::ffi::c_ulonglong =
    0xff0000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff as ::core::ffi::c_ulonglong;
pub const KEYC_CLICK_TIMEOUT: ::core::ffi::c_int = 300 as ::core::ffi::c_int;
pub const KEYC_MOUSE_LOCATION_SHIFT: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const KEYC_MOUSE_BUTTON_SHIFT: ::core::ffi::c_int = 8 as ::core::ffi::c_int;
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const MODE_MOUSE_STANDARD: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const MODE_MOUSE_BUTTON: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const MODE_CURSOR_BLINKING: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const MODE_BRACKETPASTE: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const MODE_MOUSE_ALL: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const MODE_CURSOR_VERY_VISIBLE: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const MODE_SYNC: ::core::ffi::c_int = 0x100000 as ::core::ffi::c_int;
pub const ALL_MOUSE_MODES: ::core::ffi::c_int =
    MODE_MOUSE_STANDARD | MODE_MOUSE_BUTTON | MODE_MOUSE_ALL;
pub const CURSOR_MODES: ::core::ffi::c_int =
    MODE_CURSOR | MODE_CURSOR_BLINKING | MODE_CURSOR_VERY_VISIBLE;
pub const COLOUR_FLAG_THEME: ::core::ffi::c_int = 0x4000000 as ::core::ffi::c_int;
pub const COLOUR_THEME_COUNT: ::core::ffi::c_int = 10 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PANE_EXITED: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const PANE_REDRAWSCROLLBAR: ::core::ffi::c_int = 0x8000 as ::core::ffi::c_int;
pub const PANE_ACTIVITY: ::core::ffi::c_int = 0x40000 as ::core::ffi::c_int;
pub const PANE_CLOSEONCLICK: ::core::ffi::c_int = 0x80000 as ::core::ffi::c_int;
pub const PANE_CAPTUREALLKEYS: ::core::ffi::c_int = 0x100000 as ::core::ffi::c_int;
pub const PANE_CLOSEONCANCEL: ::core::ffi::c_int = 0x400000 as ::core::ffi::c_int;
pub const WINDOW_RESIZE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const WINLINK_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINLINK_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINLINK_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINLINK_ALERTFLAGS: ::core::ffi::c_int =
    WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINDOW_SIZE_LATEST: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const PANE_STATUS_OFF: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const PANE_STATUS_TOP: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_STATUS_BOTTOM: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_MODAL: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_AUTOHIDE: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_RIGHT: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_LEFT: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const MOUSE_MASK_BUTTONS: ::core::ffi::c_int = 195 as ::core::ffi::c_int;
pub const MOUSE_MASK_SHIFT: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const MOUSE_MASK_META: ::core::ffi::c_int = 8 as ::core::ffi::c_int;
pub const MOUSE_MASK_CTRL: ::core::ffi::c_int = 16 as ::core::ffi::c_int;
pub const MOUSE_MASK_DRAG: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
pub const MOUSE_WHEEL_UP: ::core::ffi::c_int = 64 as ::core::ffi::c_int;
pub const MOUSE_WHEEL_DOWN: ::core::ffi::c_int = 65 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_1: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_2: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_3: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_6: ::core::ffi::c_int = 66 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_7: ::core::ffi::c_int = 67 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_8: ::core::ffi::c_int = 128 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_9: ::core::ffi::c_int = 129 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_10: ::core::ffi::c_int = 130 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_11: ::core::ffi::c_int = 131 as ::core::ffi::c_int;
pub const TTY_NOCURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const TTY_FREEZE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const TTY_OPENED: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const TTY_BLOCK: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CMD_READONLY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CLIENT_PASTE_TIME_LIMIT: ::core::ffi::c_int = 5 as ::core::ffi::c_int;
pub const CLIENT_TERMINAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_REDRAWWINDOW: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUS: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const CLIENT_REPEAT: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_ATTACHED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const CLIENT_EXITED: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_REDRAWBORDERS: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const CLIENT_READONLY: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_FOCUSED: ::core::ffi::c_int = 0x8000 as ::core::ffi::c_int;
pub const CLIENT_UTF8: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const CLIENT_IGNORESIZE: ::core::ffi::c_int = 0x20000 as ::core::ffi::c_int;
pub const CLIENT_IDENTIFIED: ::core::ffi::c_int = 0x40000 as ::core::ffi::c_int;
pub const CLIENT_STATUSFORCE: ::core::ffi::c_int = 0x80000 as ::core::ffi::c_int;
pub const CLIENT_DOUBLECLICK: ::core::ffi::c_int = 0x100000 as ::core::ffi::c_int;
pub const CLIENT_TRIPLECLICK: ::core::ffi::c_int = 0x200000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSTATUSALWAYS: ::core::ffi::c_int = 0x1000000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWOVERLAY: ::core::ffi::c_int = 0x2000000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL_NOOUTPUT: ::core::ffi::c_int = 0x4000000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWMENU: ::core::ffi::c_int = 0x20000000 as ::core::ffi::c_int;
pub const CLIENT_REDRAWSCROLLBARS: ::core::ffi::c_ulonglong =
    0x80000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_CONTROL_PAUSEAFTER: ::core::ffi::c_ulonglong =
    0x100000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_CONTROL_WAITEXIT: ::core::ffi::c_ulonglong =
    0x200000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_CONTROL_NEWLAYOUTS: ::core::ffi::c_ulonglong =
    0x800000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_BRACKETPASTING: ::core::ffi::c_ulonglong =
    0x1000000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_ASSUMEPASTING: ::core::ffi::c_ulonglong = 0x2000000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_NO_DETACH_ON_DESTROY: ::core::ffi::c_ulonglong =
    0x8000000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_ALLREDRAWFLAGS: ::core::ffi::c_int = CLIENT_REDRAWWINDOW
    | CLIENT_REDRAWSTATUS
    | CLIENT_REDRAWSTATUSALWAYS
    | CLIENT_REDRAWBORDERS
    | CLIENT_REDRAWOVERLAY
    | CLIENT_REDRAWMENU;
pub const CLIENT_UNATTACHEDFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const CLIENT_NODETACHFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_EXIT;
pub const KEY_BINDING_REPEAT: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;

unsafe fn server_client_core(c: *mut client) -> (CoreHandle, ClientKey) {
    (
        (*c).core_handle.expect("client missing core handle"),
        (*c).model_key.expect("client missing model key"),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_how_many() -> u_int {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut n: u_int = 0;
    n = 0 as u_int;
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null() && !(*c).flags & CLIENT_UNATTACHEDFLAGS as uint64_t != 0 {
            n = n.wrapping_add(1);
        }
        c = (*c).entry.tqe_next;
    }
    return n;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_set_overlay(
    mut c: *mut client,
    mut delay: u_int,
    mut checkcb: overlay_check_cb,
    mut modecb: overlay_mode_cb,
    mut drawcb: overlay_draw_cb,
    mut keycb: overlay_key_cb,
    mut freecb: overlay_free_cb,
    mut resizecb: overlay_resize_cb,
    mut data: *mut ::core::ffi::c_void,
) {
    let (core, key) = server_client_core(c);
    let owner = DeadlineOwner::Client(key);
    if (*c).overlay_draw.is_some() {
        server_client_clear_overlay(c);
    }
    core.disarm(owner, DeadlineKind::ClientOverlay);
    if delay != 0 as u_int {
        core.try_arm(
            owner,
            DeadlineKind::ClientOverlay,
            (*c).overlay_deadline_order
                .expect("client missing overlay deadline order"),
            Instant::now() + Duration::from_millis(u64::from(delay)),
        )
        .unwrap_or_else(|_| {
            fatal(
                b"client overlay deadline registration failed\0"
                    .as_ptr()
                    .cast(),
            )
        });
    }
    (*c).overlay_check = checkcb;
    (*c).overlay_mode = modecb;
    (*c).overlay_draw = drawcb;
    (*c).overlay_key = keycb;
    (*c).overlay_free = freecb;
    (*c).overlay_resize = resizecb;
    (*c).overlay_data = data;
    if (*c).overlay_check.is_none() {
        (*c).tty.flags |= TTY_FREEZE;
    }
    if (*c).overlay_mode.is_none() {
        (*c).tty.flags |= TTY_NOCURSOR;
    }
    window_update_focus((*(*(*c).session).curw).window);
    server_redraw_client(c);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_clear_overlay(mut c: *mut client) {
    if (*c).overlay_draw.is_none() {
        return;
    }
    let (core, key) = server_client_core(c);
    core.disarm(DeadlineOwner::Client(key), DeadlineKind::ClientOverlay);
    if (*c).overlay_free.is_some() {
        (*c).overlay_free.expect("non-null function pointer")(c, (*c).overlay_data);
    }
    (*c).overlay_check = None;
    (*c).overlay_mode = None;
    (*c).overlay_draw = None;
    (*c).overlay_key = None;
    (*c).overlay_free = None;
    (*c).overlay_resize = None;
    (*c).overlay_data = NULL;
    (*c).tty.flags &= !(TTY_FREEZE | TTY_NOCURSOR);
    if !(*c).session.is_null() {
        window_update_focus((*(*(*c).session).curw).window);
    }
    server_redraw_client(c);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_ranges_is_empty(
    mut r: *mut visible_ranges,
) -> ::core::ffi::c_int {
    let mut i: u_int = 0;
    i = 0 as u_int;
    while i < (*r).used {
        if (*(*r).ranges.offset(i as isize)).nx != 0 as u_int {
            return 0 as ::core::ffi::c_int;
        }
        i = i.wrapping_add(1);
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_ensure_ranges(mut r: *mut visible_ranges, mut n: u_int) {
    if (*r).size >= n {
        return;
    }
    (*r).ranges = xrecallocarray(
        (*r).ranges as *mut ::core::ffi::c_void,
        (*r).size as size_t,
        n as size_t,
        ::core::mem::size_of::<visible_range>(),
    ) as *mut visible_range;
    (*r).size = n;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_overlay_range(
    mut x: u_int,
    mut y: u_int,
    mut sx: u_int,
    mut sy: u_int,
    mut px: u_int,
    mut py: u_int,
    mut nx: u_int,
    mut r: *mut visible_ranges,
) {
    let mut ox: u_int = 0;
    let mut onx: u_int = 0;
    if py < y || py > y.wrapping_add(sy).wrapping_sub(1 as u_int) {
        server_client_ensure_ranges(r, 1 as u_int);
        (*(*r).ranges.offset(0isize)).px = px;
        (*(*r).ranges.offset(0isize)).nx = nx;
        (*r).used = 1 as u_int;
        return;
    }
    server_client_ensure_ranges(r, 2 as u_int);
    if px < x {
        (*(*r).ranges.offset(0isize)).px = px;
        (*(*r).ranges.offset(0isize)).nx = x.wrapping_sub(px);
        if (*(*r).ranges.offset(0isize)).nx > nx {
            (*(*r).ranges.offset(0isize)).nx = nx;
        }
    } else {
        (*(*r).ranges.offset(0isize)).px = 0 as u_int;
        (*(*r).ranges.offset(0isize)).nx = 0 as u_int;
    }
    ox = x.wrapping_add(sx);
    if px > ox {
        ox = px;
    }
    onx = px.wrapping_add(nx);
    if onx > ox {
        (*(*r).ranges.offset(1isize)).px = ox;
        (*(*r).ranges.offset(1isize)).nx = onx.wrapping_sub(ox);
    } else {
        (*(*r).ranges.offset(1isize)).px = 0 as u_int;
        (*(*r).ranges.offset(1isize)).nx = 0 as u_int;
    }
    (*r).used = 2 as u_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_check_nested(mut c: *mut client) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let Some(envent) = environment::find_entry(
        (*c).environ,
        b"TMUX\0".as_ptr() as *const ::core::ffi::c_char,
    ) else {
        return 0 as ::core::ffi::c_int;
    };
    let value = match envent.value() {
        EnvironmentValue::Cleared => ::core::ptr::null(),
        EnvironmentValue::Value(value) => value,
    };
    if *value as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    wp = window_pane_tree_RB_MINMAX(&raw mut all_window_panes, RB_NEGINF);
    while !wp.is_null() {
        if strcmp(&raw mut (*wp).tty as *mut ::core::ffi::c_char, (*c).ttyname)
            == 0 as ::core::ffi::c_int
        {
            return 1 as ::core::ffi::c_int;
        }
        wp = window_pane_tree_RB_NEXT(wp);
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_set_key_table(
    mut c: *mut client,
    mut name: *const ::core::ffi::c_char,
) {
    if name.is_null() {
        name = server_client_get_key_table(c);
    }
    key_bindings_unref_table((*c).keytable);
    (*c).keytable = key_bindings_get_table(name, 1 as ::core::ffi::c_int);
    (*(*c).keytable).references = (*(*c).keytable).references.wrapping_add(1);
    if gettimeofday(&raw mut (*(*c).keytable).activity_time, NULL) != 0 as ::core::ffi::c_int {
        fatal(b"gettimeofday failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
}
unsafe extern "C" fn server_client_key_table_activity_diff(mut c: *mut client) -> uint64_t {
    let mut diff: timeval = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    diff.tv_sec = (*c).activity_time.tv_sec - (*(*c).keytable).activity_time.tv_sec;
    diff.tv_usec = (*c).activity_time.tv_usec - (*(*c).keytable).activity_time.tv_usec;
    if diff.tv_usec < 0 as __suseconds_t {
        diff.tv_sec -= 1;
        diff.tv_usec += 1000000 as __suseconds_t;
    }
    return (diff.tv_sec as ::core::ffi::c_ulonglong)
        .wrapping_mul(1000 as ::core::ffi::c_ulonglong)
        .wrapping_add(
            (diff.tv_usec as ::core::ffi::c_ulonglong)
                .wrapping_div(1000 as ::core::ffi::c_ulonglong),
        ) as uint64_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_get_key_table(
    mut c: *mut client,
) -> *const ::core::ffi::c_char {
    let mut s: *mut session = (*c).session;
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if s.is_null() {
        return b"root\0".as_ptr() as *const ::core::ffi::c_char;
    }
    name = options_get_string(
        (*s).options,
        b"key-table\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if *name as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return b"root\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return name;
}
unsafe extern "C" fn server_client_is_default_key_table(
    mut c: *mut client,
    mut table: *mut key_table,
) -> ::core::ffi::c_int {
    return (strcmp((*table).name, server_client_get_key_table(c)) == 0 as ::core::ffi::c_int)
        as ::core::ffi::c_int;
}
pub(crate) unsafe fn server_client_create(
    mut fd: ::core::ffi::c_int,
    driver: &mut crate::app::driver::RoleDriver,
) -> *mut client {
    setblocking(fd, 0 as ::core::ffi::c_int);
    let core_handle = driver.io_context().core_handle();
    server_client_create_inner(core_handle, |c| {
        proc_add_peer(
            server_proc,
            fd,
            Some(server_client_dispatch),
            c as *mut ::core::ffi::c_void,
            driver,
        )
    })
}

pub(crate) unsafe fn server_client_create_connection(
    connection: crate::ipc::owned::AcceptedConnection,
    driver: &mut crate::app::driver::RoleDriver,
) -> *mut client {
    let core_handle = driver.io_context().core_handle();
    server_client_create_inner(core_handle, |c| {
        crate::process::proc::proc_add_peer_connection(
            server_proc,
            connection,
            Some(server_client_dispatch),
            c.cast(),
            driver,
        )
    })
}

unsafe fn server_client_create_inner(
    core_handle: CoreHandle,
    add_peer: impl FnOnce(*mut client) -> *mut tmuxpeer,
) -> *mut client {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut i: u_int = 0;
    let mut allocation = Box::<MaybeUninit<client>>::new(MaybeUninit::zeroed());
    c = allocation.as_mut_ptr();
    std::ptr::addr_of_mut!((*c).tty).write(tty::new());
    std::ptr::addr_of_mut!((*c).identified).write(OpaqueBox::new(IdentifiedDescriptors::default()));
    std::ptr::addr_of_mut!((*c).message_string).write(None);
    c = Box::into_raw(allocation).cast::<client>();
    let model_key = core_handle
        .with_registry(|registry| registry.try_register_client(std::ptr::NonNull::new_unchecked(c)))
        .unwrap_or_else(|_| fatal(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char));
    let [repeat_order, click_order, exit_order, overlay_order] = [(); 4].map(|()| {
        core_handle
            .allocate_deadline_order()
            .unwrap_or_else(|_| fatal(b"client deadline order allocation failed\0".as_ptr().cast()))
    });
    let [status_order, message_order, format_cycle_order] = [(); 3].map(|()| {
        core_handle
            .allocate_deadline_order()
            .unwrap_or_else(|_| fatal(b"client deadline order allocation failed\0".as_ptr().cast()))
    });
    (*c).core_handle = Some(core_handle);
    (*c).model_key = Some(model_key);
    (*c).repeat_deadline_order = Some(repeat_order);
    (*c).click_deadline_order = Some(click_order);
    (*c).exit_deadline_order = Some(exit_order);
    (*c).overlay_deadline_order = Some(overlay_order);
    (*c).status_deadline_order = Some(status_order);
    (*c).message_deadline_order = Some(message_order);
    (*c).format_cycle_deadline_order = Some(format_cycle_order);
    (*c).references = 1 as ::core::ffi::c_int;
    (*c).peer = add_peer(c);
    if gettimeofday(&raw mut (*c).creation_time, NULL) != 0 as ::core::ffi::c_int {
        fatal(b"gettimeofday failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    memcpy(
        &raw mut (*c).activity_time as *mut ::core::ffi::c_void,
        &raw mut (*c).creation_time as *const ::core::ffi::c_void,
        ::core::mem::size_of::<timeval>(),
    );
    (*c).environ = environment::environ_create();
    (*c).fd = -1 as ::core::ffi::c_int;
    (*c).queue = cmdq_new();
    i = 0 as u_int;
    while i < COLOUR_THEME_COUNT as u_int {
        (*c).theme_colours[i as usize] = 8 as ::core::ffi::c_int;
        i = i.wrapping_add(1);
    }
    (*c).theme = client_theme::THEME_UNKNOWN;
    status_init(c);
    (*c).flags |= CLIENT_FOCUSED as uint64_t;
    (*c).keytable = key_bindings_get_table(
        b"root\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    (*(*c).keytable).references = (*(*c).keytable).references.wrapping_add(1);
    (*c).click_wp = -1 as ::core::ffi::c_int;
    (*c).input_requests.tqh_first = ::core::ptr::null_mut::<input_request>();
    (*c).input_requests.tqh_last = &raw mut (*c).input_requests.tqh_first;
    (*c).entry.tqe_next = ::core::ptr::null_mut::<client>();
    (*c).entry.tqe_prev = server_clients.tqh_last;
    *server_clients.tqh_last = c;
    server_clients.tqh_last = &raw mut (*c).entry.tqe_next;
    log_debug(b"new client %p\0".as_ptr() as *const ::core::ffi::c_char, c);
    return c;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_open(
    mut c: *mut client,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut ttynam: *const ::core::ffi::c_char = _PATH_TTY.as_ptr();
    if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if strcmp((*c).ttyname, ttynam) == 0 as ::core::ffi::c_int
        || (isatty(STDIN_FILENO) != 0
            && {
                ttynam = ttyname(STDIN_FILENO);
                !ttynam.is_null()
            }
            && strcmp((*c).ttyname, ttynam) == 0 as ::core::ffi::c_int
            || isatty(STDOUT_FILENO) != 0
                && {
                    ttynam = ttyname(STDOUT_FILENO);
                    !ttynam.is_null()
                }
                && strcmp((*c).ttyname, ttynam) == 0 as ::core::ffi::c_int
            || isatty(STDERR_FILENO) != 0
                && {
                    ttynam = ttyname(STDERR_FILENO);
                    !ttynam.is_null()
                }
                && strcmp((*c).ttyname, ttynam) == 0 as ::core::ffi::c_int)
    {
        xasprintf(
            cause,
            b"can't use %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).ttyname,
        );
        return -1 as ::core::ffi::c_int;
    }
    if (*c).flags & CLIENT_TERMINAL as uint64_t == 0 {
        *cause = xstrdup(b"not a terminal\0".as_ptr() as *const ::core::ffi::c_char);
        return -1 as ::core::ffi::c_int;
    }
    if tty_open(&raw mut (*c).tty, cause) != 0 as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn server_client_attached_lost(mut c: *mut client) {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut found: *mut client = ::core::ptr::null_mut::<client>();
    log_debug(
        b"lost attached client %p\0".as_ptr() as *const ::core::ffi::c_char,
        c,
    );
    w = windows_RB_MINMAX(&raw mut windows, RB_NEGINF);
    while !w.is_null() {
        if (*w).latest == c as *mut ::core::ffi::c_void {
            found = ::core::ptr::null_mut::<client>();
            r#loop = server_clients.tqh_first;
            while !r#loop.is_null() {
                s = (*r#loop).session;
                if !(r#loop == c || s.is_null() || (*(*s).curw).window != w) {
                    if found.is_null()
                        || if (*r#loop).activity_time.tv_sec == (*found).activity_time.tv_sec {
                            ((*r#loop).activity_time.tv_usec > (*found).activity_time.tv_usec)
                                as ::core::ffi::c_int
                        } else {
                            ((*r#loop).activity_time.tv_sec > (*found).activity_time.tv_sec)
                                as ::core::ffi::c_int
                        } != 0
                    {
                        found = r#loop;
                    }
                }
                r#loop = (*r#loop).entry.tqe_next;
            }
            if !found.is_null() {
                server_client_update_latest(found);
            }
        }
        w = windows_RB_NEXT(w);
    }
}
unsafe extern "C" fn server_client_fire_session_changed(mut c: *mut client, mut old: *mut session) {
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
    cmd_find_from_client(&raw mut fs, c, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char, c);
    if !fs.s.is_null() {
        event_payload_set_session(
            ep,
            b"session\0".as_ptr() as *const ::core::ffi::c_char,
            fs.s,
        );
        event_payload_set_session(
            ep,
            b"new_session\0".as_ptr() as *const ::core::ffi::c_char,
            fs.s,
        );
    }
    if !old.is_null() {
        event_payload_set_session(
            ep,
            b"old_session\0".as_ptr() as *const ::core::ffi::c_char,
            old,
        );
    }
    if !fs.w.is_null() {
        event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, fs.w);
    }
    if !fs.wl.is_null() {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            (*fs.wl).idx,
        );
    } else if fs.idx != -1 as ::core::ffi::c_int {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            fs.idx,
        );
    }
    if !fs.wp.is_null() {
        event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, fs.wp);
    }
    events_fire(
        b"client-session-changed\0".as_ptr() as *const ::core::ffi::c_char,
        ep,
    );
}
unsafe extern "C" fn server_client_fire_resized(
    mut c: *mut client,
    mut old_sx: u_int,
    mut old_sy: u_int,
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
    cmd_find_from_client(&raw mut fs, c, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char, c);
    if !fs.s.is_null() {
        event_payload_set_session(
            ep,
            b"session\0".as_ptr() as *const ::core::ffi::c_char,
            fs.s,
        );
    }
    if !fs.w.is_null() {
        event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, fs.w);
    }
    if !fs.wl.is_null() {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            (*fs.wl).idx,
        );
    } else if fs.idx != -1 as ::core::ffi::c_int {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            fs.idx,
        );
    }
    if !fs.wp.is_null() {
        event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, fs.wp);
    }
    event_payload_set_uint(
        ep,
        b"width\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).tty.sx,
    );
    event_payload_set_uint(
        ep,
        b"height\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).tty.sy,
    );
    event_payload_set_uint(
        ep,
        b"old_width\0".as_ptr() as *const ::core::ffi::c_char,
        old_sx,
    );
    event_payload_set_uint(
        ep,
        b"old_height\0".as_ptr() as *const ::core::ffi::c_char,
        old_sy,
    );
    events_fire(
        b"client-resized\0".as_ptr() as *const ::core::ffi::c_char,
        ep,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_set_session(mut c: *mut client, mut s: *mut session) {
    let mut old: *mut session = (*c).session;
    if !s.is_null() && !(*c).session.is_null() && (*c).session != s {
        (*c).last_session = (*c).session;
    } else if s.is_null() {
        (*c).last_session = ::core::ptr::null_mut::<session>();
    }
    (*c).session = s;
    (*c).flags |= CLIENT_FOCUSED as uint64_t;
    if !old.is_null() && !(*old).curw.is_null() {
        window_update_focus((*(*old).curw).window);
    }
    if !s.is_null() {
        (*(*(*s).curw).window).latest = c as *mut ::core::ffi::c_void;
        recalculate_sizes();
        window_update_focus((*(*s).curw).window);
        session_update_activity(s, ::core::ptr::null_mut::<timeval>());
        session_theme_changed(s);
        gettimeofday(&raw mut (*s).last_attached_time, NULL);
        (*(*s).curw).flags &= !WINLINK_ALERTFLAGS;
        alerts_check_session(s);
        tty_update_client_offset(c);
        status_timer_start(c);
        server_client_fire_session_changed(c, old);
        server_redraw_client(c);
    }
    server_check_unattached();
    server_update_socket();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_lost(mut c: *mut client) {
    if (*c).flags & CLIENT_TERMINAL as uint64_t != 0
        && (*(*c).tty.native).lifecycle != crate::terminal::tty::TtyNativeLifecycle::Closed
    {
        (*c).flags |= CLIENT_DEAD as uint64_t;
        tty_free(&raw mut (*c).tty);
        return;
    }
    server_client_lost_finish(c);
}

unsafe fn server_client_lost_finish(mut c: *mut client) {
    if (*c).teardown_started != 0 {
        return;
    }
    (*c).teardown_started = 1;
    if cfg_client == c {
        cfg_client = ::core::ptr::null_mut::<client>();
    }
    (*c).flags |= CLIENT_DEAD as uint64_t;
    let (core, key) = server_client_core(c);
    core.remove_deadline_owner(DeadlineOwner::Client(key));
    server_client_clear_overlay(c);
    status_prompt_clear(c);
    status_message_clear(c);
    let scope = FileScope::Client(key);
    for file in file_keys(core, scope) {
        file_fire_done(core, file, EINTR);
    }
    if !(*c).entry.tqe_next.is_null() {
        (*(*c).entry.tqe_next).entry.tqe_prev = (*c).entry.tqe_prev;
    } else {
        server_clients.tqh_last = (*c).entry.tqe_prev;
    }
    *(*c).entry.tqe_prev = (*c).entry.tqe_next;
    log_debug(
        b"lost client %p\0".as_ptr() as *const ::core::ffi::c_char,
        c,
    );
    if (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
        server_client_attached_lost(c);
        events_fire_client(
            b"client-detached\0".as_ptr() as *const ::core::ffi::c_char,
            c,
        );
    }
    if !(*c).name.is_null() && (*c).flags & (CLIENT_CONTROL | CLIENT_TERMINAL) as uint64_t != 0 {
        events_fire_client(b"client-closed\0".as_ptr() as *const ::core::ffi::c_char, c);
    }
    if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        control_stop(c);
    }
    if (*c).flags & CLIENT_TERMINAL as uint64_t != 0 {
        tty_free(&raw mut (*c).tty);
    }
    free((*c).ttyname as *mut ::core::ffi::c_void);
    free((*c).clipboard_panes as *mut ::core::ffi::c_void);
    free((*c).term_name as *mut ::core::ffi::c_void);
    free((*c).term_type as *mut ::core::ffi::c_void);
    tty_term_free_list((*c).term_caps, (*c).term_ncaps);
    status_free(c);
    input_cancel_requests(c);
    free((*c).title as *mut ::core::ffi::c_void);
    free((*c).path as *mut ::core::ffi::c_void);
    free((*c).cwd as *mut ::core::ffi::c_void);
    free((*c).exit_session as *mut ::core::ffi::c_void);
    free((*c).exit_message as *mut ::core::ffi::c_void);
    key_bindings_unref_table((*c).keytable);
    // `status_message_clear` above already released any message still being
    // shown; this releases one left by a path that did not go through it, so
    // the client never reaches its own drop still owning a message.
    (*c).message_string = None;
    prompt_free((*c).prompt);
    format_lost_client(core, c);
    environment::environ_free((*c).environ);
    proc_remove_peer((*c).peer);
    (*c).peer = ::core::ptr::null_mut::<tmuxpeer>();
    // A control client that got as far as `control_start` hands the rest of
    // teardown to the endpoint close barrier, which ends in `control_finalize`
    // releasing this reference through `server_client_control_closed`. A
    // client that died before that -- an identification cut short, say -- has
    // no barrier to wait for and still owns whatever it was given, so it
    // finishes here.
    if !(*c).control_state.is_null() {
        recalculate_sizes();
        server_check_unattached();
        server_update_socket();
        return;
    }
    let identified = client_identified(c);
    identified.stdin = None;
    identified.stdout = None;
    server_client_unref(c);
    recalculate_sizes();
    server_check_unattached();
    server_update_socket();
}

/// Release the active-list owner's client reference after the control endpoint
/// join set and terminal fences have completed. The model registration remains
/// valid until the final reference queues its typed deferred free.
pub(crate) unsafe fn server_client_control_closed(c: *mut client) {
    assert!((*c).flags & CLIENT_CONTROL as uint64_t != 0);
    assert!((*c).teardown_started != 0);
    assert!((*c).control_state.is_null());
    assert!(client_identified(c).stdin.is_none());
    assert!(client_identified(c).stdout.is_none());
    server_client_unref(c);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_unref(mut c: *mut client) {
    log_debug(
        b"unref client %p (%d references)\0".as_ptr() as *const ::core::ffi::c_char,
        c,
        (*c).references,
    );
    (*c).references -= 1;
    if (*c).references == 0 as ::core::ffi::c_int {
        let (core, key) = server_client_core(c);
        core.try_defer_free(DeferredFree::Client(key))
            .unwrap_or_else(|_| fatal(b"client deferred free queue is full\0".as_ptr().cast()));
    }
}
pub(crate) unsafe fn server_client_free_deferred(mut c: *mut client) {
    log_debug(
        b"free client %p (%d references)\0".as_ptr() as *const ::core::ffi::c_char,
        c,
        (*c).references,
    );
    redraw_free_scene((*c).redraw_scene);
    cmdq_free((*c).queue);
    if (*c).references == 0 as ::core::ffi::c_int {
        free((*c).name as *mut ::core::ffi::c_void);
        free((*c).user as *mut ::core::ffi::c_void);
        let core_handle = (*c).core_handle.expect("client missing core handle");
        let model_key = (*c).model_key.expect("client missing model key");
        let registered = core_handle
            .with_registry(|registry| registry.unregister_client(model_key))
            .expect("client model registration missing");
        assert_eq!(registered.as_ptr(), c, "client model registration changed");
        (*c).core_handle = None;
        (*c).model_key = None;
        drop(Box::from_raw(c));
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_suspend(mut c: *mut client) {
    let mut s: *mut session = (*c).session;
    if s.is_null() || (*c).flags & CLIENT_UNATTACHEDFLAGS as uint64_t != 0 {
        return;
    }
    tty_stop_tty(&raw mut (*c).tty);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_detach(mut c: *mut client, mut msgtype_0: msgtype) {
    let mut s: *mut session = (*c).session;
    if s.is_null() || (*c).flags & CLIENT_NODETACHFLAGS as uint64_t != 0 {
        return;
    }
    (*c).flags |= CLIENT_EXIT as uint64_t;
    (*c).exit_type = C2Rust_Unnamed_34::CLIENT_EXIT_DETACH;
    (*c).exit_msgtype = msgtype_0;
    (*c).exit_session = xstrdup((*s).name);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_exec(
    mut c: *mut client,
    mut cmd: *const ::core::ffi::c_char,
) {
    let mut s: *mut session = (*c).session;
    let mut msg: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut shell: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cmdsize: size_t = 0;
    let mut shellsize: size_t = 0;
    if *cmd as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
        return;
    }
    cmdsize = strlen(cmd).wrapping_add(1 as size_t);
    if !s.is_null() {
        shell = options_get_string(
            (*s).options,
            b"default-shell\0".as_ptr() as *const ::core::ffi::c_char,
        );
    } else {
        shell = options_get_string(
            global_s_options,
            b"default-shell\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    if checkshell(shell) == 0 {
        shell = _PATH_BSHELL.as_ptr();
    }
    shellsize = strlen(shell).wrapping_add(1 as size_t);
    msg = xmalloc(cmdsize.wrapping_add(shellsize)) as *mut ::core::ffi::c_char;
    memcpy(
        msg as *mut ::core::ffi::c_void,
        cmd as *const ::core::ffi::c_void,
        cmdsize,
    );
    memcpy(
        msg.offset(cmdsize as isize) as *mut ::core::ffi::c_void,
        shell as *const ::core::ffi::c_void,
        shellsize,
    );
    proc_send(
        (*c).peer,
        msgtype::MSG_EXEC,
        -1 as ::core::ffi::c_int,
        msg as *const ::core::ffi::c_void,
        cmdsize.wrapping_add(shellsize),
    );
    free(msg as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn server_client_in_scrollbar_area(
    mut wp: *mut window_pane,
    mut px: ::core::ffi::c_int,
    mut py: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut w: *mut window = (*wp).window;
    let mut width: u_int = 0;
    let mut pad: u_int = 0;
    let mut total: u_int = 0;
    let mut start: ::core::ffi::c_int = 0;
    let mut end: ::core::ffi::c_int = 0;
    if window_pane_scrollbar_overlay(wp) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    if py < (*wp).yoff || py >= (*wp).yoff + (*wp).sy as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    width = (*wp).scrollbar_style.width as u_int;
    pad = (*wp).scrollbar_style.pad as u_int;
    total = width.wrapping_add(pad);
    if total == 0 as u_int || total > (*wp).sx {
        total = (*wp).sx;
    }
    if (*w).sb_pos == PANE_SCROLLBARS_LEFT {
        start = (*wp).xoff;
        end = (*wp).xoff + total as ::core::ffi::c_int - 1 as ::core::ffi::c_int;
    } else {
        end = (*wp).xoff + (*wp).sx as ::core::ffi::c_int - 1 as ::core::ffi::c_int;
        start = end - total as ::core::ffi::c_int + 1 as ::core::ffi::c_int;
    }
    return (px >= start && px <= end) as ::core::ffi::c_int;
}
unsafe extern "C" fn server_client_update_scrollbar_hover(
    mut c: *mut client,
    mut r#type: ::core::ffi::c_int,
    mut px: ::core::ffi::c_int,
    mut py: ::core::ffi::c_int,
) {
    let mut w: *mut window = (*(*(*c).session).curw).window;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if r#type != key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int {
        return;
    }
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if window_pane_is_visible(wp) != 0 {
            if server_client_in_scrollbar_area(wp, px, py) != 0 {
                (*wp).sb_auto_hover = 1 as ::core::ffi::c_int;
                window_pane_scrollbar_show(wp, 1 as ::core::ffi::c_int);
            } else {
                (*wp).sb_auto_hover = 0 as ::core::ffi::c_int;
                window_pane_scrollbar_start_timer(wp);
            }
        }
        wp = (*wp).entry.tqe_next;
    }
}
unsafe extern "C" fn server_client_check_mouse_in_pane(
    mut wp: *mut window_pane,
    mut px: ::core::ffi::c_int,
    mut py: ::core::ffi::c_int,
    mut sl_mpos: *mut u_int,
) -> key_code_mouse_location {
    let mut w: *mut window = (*wp).window;
    let mut fwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut pane_status: ::core::ffi::c_int = 0;
    let mut sb_w: ::core::ffi::c_int = 0;
    let mut sb_pad: ::core::ffi::c_int = 0;
    let mut pane_status_line: ::core::ffi::c_int = 0;
    let mut sl_top: ::core::ffi::c_int = 0;
    let mut sl_bottom: ::core::ffi::c_int = 0;
    let mut bdr_bottom: ::core::ffi::c_int = 0;
    let mut bdr_top: ::core::ffi::c_int = 0;
    let mut bdr_left: ::core::ffi::c_int = 0;
    let mut bdr_right: ::core::ffi::c_int = 0;
    let mut sb_start: ::core::ffi::c_int = 0;
    let mut sb_end: ::core::ffi::c_int = 0;
    let mut sb_overlay: ::core::ffi::c_int = 0;
    pane_status = window_pane_get_pane_status(wp);
    sb_overlay = window_pane_scrollbar_overlay(wp);
    if window_pane_scrollbar_visible(wp) != 0 {
        sb_w = (*wp).scrollbar_style.width;
        sb_pad = (*wp).scrollbar_style.pad;
        if sb_overlay != 0 && sb_w > (*wp).sx as ::core::ffi::c_int {
            sb_w = (*wp).sx as ::core::ffi::c_int;
        }
    } else {
        sb_w = 0 as ::core::ffi::c_int;
        sb_pad = 0 as ::core::ffi::c_int;
    }
    if pane_status == PANE_STATUS_TOP {
        pane_status_line = (*wp).yoff - 1 as ::core::ffi::c_int;
    } else if pane_status == PANE_STATUS_BOTTOM {
        pane_status_line = ((*wp).yoff as u_int).wrapping_add((*wp).sy) as ::core::ffi::c_int;
    } else {
        pane_status_line = -1 as ::core::ffi::c_int;
    }
    bdr_left = (*wp).xoff - 1 as ::core::ffi::c_int;
    if sb_overlay == 0 && (*w).sb_pos == PANE_SCROLLBARS_LEFT {
        bdr_left -= sb_pad + sb_w;
    }
    if sb_overlay != 0
        && sb_w != 0 as ::core::ffi::c_int
        && py >= (*wp).yoff
        && py < (*wp).yoff + (*wp).sy as ::core::ffi::c_int
        && px >= (*wp).xoff
        && px < (*wp).xoff + (*wp).sx as ::core::ffi::c_int
    {
        if (*w).sb_pos == PANE_SCROLLBARS_LEFT {
            sb_start = (*wp).xoff;
            sb_end = sb_start + sb_w - 1 as ::core::ffi::c_int;
        } else {
            sb_end = (*wp).xoff + (*wp).sx as ::core::ffi::c_int - 1 as ::core::ffi::c_int;
            sb_start = sb_end - sb_w + 1 as ::core::ffi::c_int;
        }
        if px >= sb_start && px <= sb_end {
            sl_top = ((*wp).yoff as u_int).wrapping_add((*wp).sb_slider_y) as ::core::ffi::c_int;
            sl_bottom = ((*wp).yoff as u_int)
                .wrapping_add((*wp).sb_slider_y)
                .wrapping_add((*wp).sb_slider_h)
                .wrapping_sub(1 as u_int) as ::core::ffi::c_int;
            if py < sl_top {
                return key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_UP;
            } else if py >= sl_top && py <= sl_bottom {
                *sl_mpos = (py as u_int)
                    .wrapping_sub((*wp).sb_slider_y)
                    .wrapping_sub((*wp).yoff as u_int);
                return key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER;
            } else {
                return key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_DOWN;
            }
        }
        return key_code_mouse_location::KEYC_MOUSE_LOCATION_PANE;
    }
    if (pane_status != PANE_STATUS_OFF
        && py != pane_status_line
        && py != (*wp).yoff + (*wp).sy as ::core::ffi::c_int
        || (*wp).yoff == 0 as ::core::ffi::c_int && py < (*wp).sy as ::core::ffi::c_int
        || py >= (*wp).yoff && py < (*wp).yoff + (*wp).sy as ::core::ffi::c_int)
        && ((*w).sb_pos == PANE_SCROLLBARS_RIGHT
            && px < (*wp).xoff + (*wp).sx as ::core::ffi::c_int + sb_pad + sb_w
            || (*w).sb_pos == PANE_SCROLLBARS_LEFT
                && px < (*wp).xoff + (*wp).sx as ::core::ffi::c_int - sb_pad - sb_w)
    {
        if (*w).sb_pos == PANE_SCROLLBARS_RIGHT
            && (px >= (*wp).xoff + (*wp).sx as ::core::ffi::c_int + sb_pad
                && px < (*wp).xoff + (*wp).sx as ::core::ffi::c_int + sb_pad + sb_w)
            || (*w).sb_pos == PANE_SCROLLBARS_LEFT
                && (px >= (*wp).xoff - sb_pad - sb_w && px < (*wp).xoff - sb_pad)
        {
            sl_top = ((*wp).yoff as u_int).wrapping_add((*wp).sb_slider_y) as ::core::ffi::c_int;
            sl_bottom = ((*wp).yoff as u_int)
                .wrapping_add((*wp).sb_slider_y)
                .wrapping_add((*wp).sb_slider_h)
                .wrapping_sub(1 as u_int) as ::core::ffi::c_int;
            if py < sl_top {
                return key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_UP;
            } else if py >= sl_top && py <= sl_bottom {
                *sl_mpos = (py as u_int)
                    .wrapping_sub((*wp).sb_slider_y)
                    .wrapping_sub((*wp).yoff as u_int);
                return key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER;
            } else {
                return key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_DOWN;
            }
        } else if window_pane_is_floating(wp) != 0
            && window_pane_get_pane_lines(wp).0 != pane_lines::PANE_LINES_NONE.0
            && (px == bdr_left
                || py == (*wp).yoff - 1 as ::core::ffi::c_int
                || py == (*wp).yoff + (*wp).sy as ::core::ffi::c_int)
        {
            return key_code_mouse_location::KEYC_MOUSE_LOCATION_BORDER;
        } else {
            return key_code_mouse_location::KEYC_MOUSE_LOCATION_PANE;
        }
    } else {
        fwp = (*w).panes.tqh_first;
        while !fwp.is_null() {
            if window_pane_is_visible(fwp) != 0 {
                if !(window_pane_is_floating(fwp) != 0
                    && window_pane_get_pane_lines(fwp).0 == pane_lines::PANE_LINES_NONE.0)
                {
                    if window_pane_scrollbar_reserve(fwp) != 0 {
                        sb_w = (*fwp).scrollbar_style.width;
                        sb_pad = (*fwp).scrollbar_style.pad;
                    } else {
                        sb_w = 0 as ::core::ffi::c_int;
                        sb_pad = 0 as ::core::ffi::c_int;
                    }
                    bdr_top = (*fwp).yoff - 1 as ::core::ffi::c_int;
                    bdr_bottom =
                        ((*fwp).yoff as u_int).wrapping_add((*fwp).sy) as ::core::ffi::c_int;
                    bdr_left = (*fwp).xoff - 1 as ::core::ffi::c_int;
                    if (*w).sb_pos == PANE_SCROLLBARS_LEFT {
                        bdr_left -= sb_pad + sb_w;
                        bdr_right =
                            ((*fwp).xoff as u_int).wrapping_add((*fwp).sx) as ::core::ffi::c_int;
                    } else {
                        bdr_right = ((*fwp).xoff as u_int)
                            .wrapping_add((*fwp).sx)
                            .wrapping_add(sb_pad as u_int)
                            .wrapping_add(sb_w as u_int)
                            as ::core::ffi::c_int;
                    }
                    if py >= (*fwp).yoff - 1 as ::core::ffi::c_int
                        && py <= (*fwp).yoff + (*fwp).sy as ::core::ffi::c_int
                    {
                        if px == bdr_right {
                            break;
                        }
                        if window_pane_is_floating(wp) != 0 {
                            if px == bdr_left {
                                break;
                            }
                        }
                    }
                    if px >= bdr_left && px <= (*fwp).xoff + (*fwp).sx as ::core::ffi::c_int {
                        bdr_bottom =
                            ((*fwp).yoff as u_int).wrapping_add((*fwp).sy) as ::core::ffi::c_int;
                        if py == bdr_bottom {
                            break;
                        }
                        if py == bdr_top {
                            break;
                        }
                    }
                }
            }
            fwp = (*fwp).entry.tqe_next;
        }
        if !fwp.is_null() {
            return key_code_mouse_location::KEYC_MOUSE_LOCATION_BORDER;
        }
    }
    return key_code_mouse_location::KEYC_MOUSE_LOCATION_NOWHERE;
}
unsafe extern "C" fn server_client_check_mouse(
    mut c: *mut client,
    mut event: *mut key_event,
) -> key_code {
    let mut m: *mut mouse_event = &raw mut (*event).m;
    let mut s: *mut session = (*c).session;
    let mut fs: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window = (*(*s).curw).window;
    let mut fwl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut fwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut px: u_int = 0;
    let mut py: u_int = 0;
    let mut n: u_int = 0;
    let mut sl_mpos: u_int = 0 as u_int;
    let mut b: u_int = 0;
    let mut bn: u_int = 0;
    let mut ignore: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut modal_drag: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut key: key_code = 0;
    let (core, client_key) = server_client_core(c);
    let deadline_owner = DeadlineOwner::Client(client_key);
    let mut sr: *mut style_range = ::core::ptr::null_mut::<style_range>();
    let mut r#type: key_code_type = key_code_type::KEYC_TYPE_NOTYPE;
    let mut loc: key_code_mouse_location = key_code_mouse_location::KEYC_MOUSE_LOCATION_NOWHERE;
    log_debug(
        b"%s mouse %02x at %u,%u (last %u,%u) (%d)\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*m).b,
        (*m).x,
        (*m).y,
        (*m).lx,
        (*m).ly,
        (*c).tty.mouse_drag_flag,
    );
    if (*c).tty.mouse_last_pane != -1 as ::core::ffi::c_int {
        lwp = window_pane_find_by_id(PaneId::new((*c).tty.mouse_last_pane as u_int));
        if !lwp.is_null() {
            log_debug(
                b"%s mouse last pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
                (*lwp).id.get(),
            );
        }
    }
    '_have_event: {
        if (*event).key == key_code_special::KEYC_DOUBLECLICK.0 as key_code {
            r#type = key_code_type::KEYC_TYPE_DOUBLECLICK;
            x = (*m).x;
            y = (*m).y;
            b = (*m).b;
            ignore = 1 as ::core::ffi::c_int;
            log_debug(
                b"double-click at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                x,
                y,
            );
        } else if (*m).sgr_type != ' ' as u_int
            && (*m).sgr_b & MOUSE_MASK_DRAG as u_int != 0
            && (*m).sgr_b & MOUSE_MASK_BUTTONS as u_int == 3 as u_int
            || (*m).sgr_type == ' ' as u_int
                && (*m).b & MOUSE_MASK_DRAG as u_int != 0
                && (*m).b & MOUSE_MASK_BUTTONS as u_int == 3 as u_int
                && (*m).lb & MOUSE_MASK_BUTTONS as u_int == 3 as u_int
        {
            r#type = key_code_type::KEYC_TYPE_MOUSEMOVE;
            x = (*m).x;
            y = (*m).y;
            b = 0 as u_int;
            log_debug(
                b"move at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                x,
                y,
            );
        } else if (*m).b & MOUSE_MASK_DRAG as u_int != 0 {
            r#type = key_code_type::KEYC_TYPE_MOUSEDRAG;
            if (*c).tty.mouse_drag_flag != 0 {
                x = (*m).x;
                y = (*m).y;
                b = (*m).b;
                if x == (*m).lx && y == (*m).ly {
                    return key_code_special::KEYC_UNKNOWN.0 as key_code;
                }
                log_debug(
                    b"drag update at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                    x,
                    y,
                );
            } else {
                x = (*m).lx;
                y = (*m).ly;
                b = (*m).lb;
                log_debug(
                    b"drag start at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                    x,
                    y,
                );
            }
        } else if (*m).b & MOUSE_MASK_BUTTONS as u_int == MOUSE_WHEEL_UP as u_int
            || (*m).b & MOUSE_MASK_BUTTONS as u_int == MOUSE_WHEEL_DOWN as u_int
        {
            if (*m).b & MOUSE_MASK_BUTTONS as u_int == MOUSE_WHEEL_UP as u_int {
                r#type = key_code_type::KEYC_TYPE_WHEELUP;
            } else {
                r#type = key_code_type::KEYC_TYPE_WHEELDOWN;
            }
            x = (*m).x;
            y = (*m).y;
            b = (*m).b;
            log_debug(
                b"wheel at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                x,
                y,
            );
        } else if (*m).b & MOUSE_MASK_BUTTONS as u_int == 3 as u_int {
            r#type = key_code_type::KEYC_TYPE_MOUSEUP;
            x = (*m).x;
            y = (*m).y;
            b = (*m).lb;
            if (*m).sgr_type == 'm' as u_int {
                b = (*m).sgr_b;
            }
            log_debug(
                b"up at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                x,
                y,
            );
        } else {
            if (*c).flags & CLIENT_DOUBLECLICK as uint64_t != 0 {
                core.disarm(deadline_owner, DeadlineKind::ClientClick);
                (*c).flags &= !CLIENT_DOUBLECLICK as uint64_t;
                r#type = key_code_type::KEYC_TYPE_SECONDCLICK;
                x = (*m).x;
                y = (*m).y;
                b = (*m).b;
                log_debug(
                    b"second-click at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                    x,
                    y,
                );
                (*c).flags |= CLIENT_TRIPLECLICK as uint64_t;
            } else if (*c).flags & CLIENT_TRIPLECLICK as uint64_t != 0 {
                core.disarm(deadline_owner, DeadlineKind::ClientClick);
                (*c).flags &= !CLIENT_TRIPLECLICK as uint64_t;
                r#type = key_code_type::KEYC_TYPE_TRIPLECLICK;
                x = (*m).x;
                y = (*m).y;
                b = (*m).b;
                log_debug(
                    b"triple-click at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                    x,
                    y,
                );
                break '_have_event;
            }
            if r#type.0 == key_code_type::KEYC_TYPE_NOTYPE.0 {
                r#type = key_code_type::KEYC_TYPE_MOUSEDOWN;
                x = (*m).x;
                y = (*m).y;
                b = (*m).b;
                log_debug(
                    b"down at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                    x,
                    y,
                );
                (*c).flags |= CLIENT_DOUBLECLICK as uint64_t;
            }
        }
    }
    if r#type.0 == key_code_type::KEYC_TYPE_NOTYPE.0 {
        return key_code_special::KEYC_UNKNOWN.0 as key_code;
    }
    (*m).s = (*s).id.get() as ::core::ffi::c_int;
    (*m).w = -1 as ::core::ffi::c_int;
    (*m).wp = -1 as ::core::ffi::c_int;
    (*m).ignore = ignore;
    (*m).statusat = status_at_line(c);
    (*m).statuslines = status_line_size(c);
    if (*m).statusat != -1 as ::core::ffi::c_int
        && y >= (*m).statusat as u_int
        && y < ((*m).statusat as u_int).wrapping_add((*m).statuslines)
    {
        sr = status_get_range(c, x, y.wrapping_sub((*m).statusat as u_int));
        if sr.is_null() {
            loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS_DEFAULT;
        } else {
            match (*sr).r#type {
                style_range_type::STYLE_RANGE_NONE => {
                    return key_code_special::KEYC_UNKNOWN.0 as key_code;
                }
                style_range_type::STYLE_RANGE_LEFT => {
                    log_debug(b"mouse range: left\0".as_ptr() as *const ::core::ffi::c_char);
                    loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS_LEFT;
                }
                style_range_type::STYLE_RANGE_RIGHT => {
                    log_debug(b"mouse range: right\0".as_ptr() as *const ::core::ffi::c_char);
                    loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS_RIGHT;
                }
                style_range_type::STYLE_RANGE_PANE => {
                    fwp = window_pane_find_by_id(PaneId::new((*sr).argument));
                    if fwp.is_null() {
                        return key_code_special::KEYC_UNKNOWN.0 as key_code;
                    }
                    (*m).wp = (*sr).argument as ::core::ffi::c_int;
                    log_debug(
                        b"mouse range: pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
                        (*m).wp,
                    );
                    loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS;
                }
                style_range_type::STYLE_RANGE_WINDOW => {
                    fwl = winlink_find_by_index(
                        &raw mut (*s).windows,
                        (*sr).argument as ::core::ffi::c_int,
                    );
                    if fwl.is_null() {
                        return key_code_special::KEYC_UNKNOWN.0 as key_code;
                    }
                    (*m).w = (*(*fwl).window).id.get() as ::core::ffi::c_int;
                    log_debug(
                        b"mouse range: window @%u\0".as_ptr() as *const ::core::ffi::c_char,
                        (*m).w,
                    );
                    loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS;
                }
                style_range_type::STYLE_RANGE_SESSION => {
                    fs = session_find_by_id(SessionId::new((*sr).argument));
                    if fs.is_null() {
                        return key_code_special::KEYC_UNKNOWN.0 as key_code;
                    }
                    (*m).s = (*sr).argument as ::core::ffi::c_int;
                    log_debug(
                        b"mouse range: session $%u\0".as_ptr() as *const ::core::ffi::c_char,
                        (*m).s,
                    );
                    loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS;
                }
                style_range_type::STYLE_RANGE_USER => {
                    log_debug(b"mouse range: user\0".as_ptr() as *const ::core::ffi::c_char);
                    loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_STATUS;
                }
                style_range_type::STYLE_RANGE_CONTROL => {
                    n = (*sr).argument;
                    log_debug(
                        b"mouse range: control %u\0".as_ptr() as *const ::core::ffi::c_char,
                        n,
                    );
                    loc = key_code_mouse_location(
                        (key_code_mouse_location::KEYC_MOUSE_LOCATION_CONTROL0.0
                            as ::core::ffi::c_int as u_int)
                            .wrapping_add(n),
                    );
                }
                _ => {}
            }
        }
    }
    if loc.0 == key_code_mouse_location::KEYC_MOUSE_LOCATION_NOWHERE.0
        && (*c).tty.mouse_scrolling_flag != 0
    {
        if !lwp.is_null() {
            loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER;
            (*m).wp = (*lwp).id.get() as ::core::ffi::c_int;
            (*m).w = (*(*lwp).window).id.get() as ::core::ffi::c_int;
        }
    } else if loc.0 == key_code_mouse_location::KEYC_MOUSE_LOCATION_NOWHERE.0 {
        px = x;
        if (*m).statusat == 0 as ::core::ffi::c_int && y >= (*m).statuslines {
            py = y.wrapping_sub((*m).statuslines);
        } else if (*m).statusat > 0 as ::core::ffi::c_int && y >= (*m).statusat as u_int {
            py = ((*m).statusat - 1 as ::core::ffi::c_int) as u_int;
        } else {
            py = y;
        }
        tty_window_offset(
            &raw mut (*c).tty,
            &raw mut (*m).ox,
            &raw mut (*m).oy,
            &raw mut sx,
            &raw mut sy,
        );
        log_debug(
            b"mouse window @%u at %u,%u (%ux%u)\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id.get(),
            (*m).ox,
            (*m).oy,
            sx,
            sy,
        );
        if px > sx || py > sy {
            server_client_update_scrollbar_hover(
                c,
                r#type.0 as ::core::ffi::c_int,
                -1 as ::core::ffi::c_int,
                -1 as ::core::ffi::c_int,
            );
            return key_code_special::KEYC_UNKNOWN.0 as key_code;
        }
        px = px.wrapping_add((*m).ox);
        py = py.wrapping_add((*m).oy);
        if !(*w).modal.is_null() && window_pane_contains((*w).modal, px, py) == 0 {
            if lwp == (*w).modal
                && (*c).tty.mouse_drag_flag != 0 as ::core::ffi::c_int
                && (r#type.0 == key_code_type::KEYC_TYPE_MOUSEDRAG.0
                    || r#type.0 == key_code_type::KEYC_TYPE_MOUSEUP.0)
            {
                modal_drag = 1 as ::core::ffi::c_int;
                wp = lwp;
                loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_PANE;
                (*m).wp = (*wp).id.get() as ::core::ffi::c_int;
                (*m).w = (*(*wp).window).id.get() as ::core::ffi::c_int;
            } else {
                server_client_update_scrollbar_hover(
                    c,
                    r#type.0 as ::core::ffi::c_int,
                    -1 as ::core::ffi::c_int,
                    -1 as ::core::ffi::c_int,
                );
                (*c).tty.mouse_drag_update = None;
                (*c).tty.mouse_drag_release = None;
                (*c).tty.mouse_drag_flag = 0 as ::core::ffi::c_int;
                (*c).tty.mouse_scrolling_flag = 0 as ::core::ffi::c_int;
                (*c).tty.mouse_slider_mpos = -1 as ::core::ffi::c_int;
                (*c).tty.mouse_last_pane = -1 as ::core::ffi::c_int;
                if (*(*w).modal).flags & PANE_CLOSEONCLICK != 0
                    && (r#type.0 == key_code_type::KEYC_TYPE_MOUSEDOWN.0
                        || r#type.0 == key_code_type::KEYC_TYPE_SECONDCLICK.0
                        || r#type.0 == key_code_type::KEYC_TYPE_TRIPLECLICK.0)
                {
                    server_kill_pane((*w).modal);
                }
                return key_code_special::KEYC_UNKNOWN.0 as key_code;
            }
        }
        server_client_update_scrollbar_hover(
            c,
            r#type.0 as ::core::ffi::c_int,
            px as ::core::ffi::c_int,
            py as ::core::ffi::c_int,
        );
        if modal_drag == 0 {
            if r#type.0 == key_code_type::KEYC_TYPE_MOUSEDRAG.0 && !lwp.is_null() {
                wp = lwp;
            } else {
                wp = window_get_active_at(w, px, py);
            }
        }
        if wp.is_null() {
            loc = key_code_mouse_location::KEYC_MOUSE_LOCATION_EMPTY;
            (*m).w = (*w).id.get() as ::core::ffi::c_int;
            log_debug(
                b"mouse %u,%u on empty area\0".as_ptr() as *const ::core::ffi::c_char,
                x,
                y,
            );
        } else {
            if modal_drag == 0 {
                loc = server_client_check_mouse_in_pane(
                    wp,
                    px as ::core::ffi::c_int,
                    py as ::core::ffi::c_int,
                    &raw mut sl_mpos,
                );
            }
            if loc.0 == key_code_mouse_location::KEYC_MOUSE_LOCATION_PANE.0 {
                log_debug(
                    b"mouse %u,%u on pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
                    x,
                    y,
                    (*wp).id.get(),
                );
            } else if loc.0 == key_code_mouse_location::KEYC_MOUSE_LOCATION_BORDER.0 {
                sr = window_pane_status_get_range(wp, px, py);
                if !sr.is_null() {
                    n = (*sr).argument;
                    loc = key_code_mouse_location(
                        (key_code_mouse_location::KEYC_MOUSE_LOCATION_CONTROL0.0
                            as ::core::ffi::c_int as u_int)
                            .wrapping_add(n),
                    );
                }
                log_debug(
                    b"mouse on pane %%%u border\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id.get(),
                );
            } else if loc.0 == key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_UP.0
                || loc.0 == key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER.0
                || loc.0 == key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_DOWN.0
            {
                log_debug(
                    b"mouse on pane %%%u scrollbar\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id.get(),
                );
            }
            (*m).wp = (*wp).id.get() as ::core::ffi::c_int;
            (*m).w = (*(*wp).window).id.get() as ::core::ffi::c_int;
        }
    } else {
        server_client_update_scrollbar_hover(
            c,
            r#type.0 as ::core::ffi::c_int,
            -1 as ::core::ffi::c_int,
            -1 as ::core::ffi::c_int,
        );
    }
    if r#type.0 == key_code_type::KEYC_TYPE_MOUSEDOWN.0
        || r#type.0 == key_code_type::KEYC_TYPE_SECONDCLICK.0
        || r#type.0 == key_code_type::KEYC_TYPE_TRIPLECLICK.0
    {
        if r#type.0 != key_code_type::KEYC_TYPE_MOUSEDOWN.0
            && ((*m).b != (*c).click_button
                || loc.0 != key_code_mouse_location((*c).click_loc as ::core::ffi::c_uint).0
                || (*m).wp != (*c).click_wp)
        {
            r#type = key_code_type::KEYC_TYPE_MOUSEDOWN;
            log_debug(
                b"click sequence reset at %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
                x,
                y,
            );
            (*c).flags &= !CLIENT_TRIPLECLICK as uint64_t;
            (*c).flags |= CLIENT_DOUBLECLICK as uint64_t;
        }
        if r#type.0 != key_code_type::KEYC_TYPE_TRIPLECLICK.0
            && KEYC_CLICK_TIMEOUT != 0 as ::core::ffi::c_int
        {
            memcpy(
                &raw mut (*c).click_event as *mut ::core::ffi::c_void,
                m as *const ::core::ffi::c_void,
                ::core::mem::size_of::<mouse_event>(),
            );
            (*c).click_button = (*m).b;
            (*c).click_loc = loc.0 as ::core::ffi::c_int;
            (*c).click_wp = (*m).wp;
            log_debug(b"click timer started\0".as_ptr() as *const ::core::ffi::c_char);
            core.try_arm(
                deadline_owner,
                DeadlineKind::ClientClick,
                (*c).click_deadline_order
                    .expect("client missing click deadline order"),
                Instant::now() + Duration::from_millis(KEYC_CLICK_TIMEOUT as u64),
            )
            .unwrap_or_else(|_| {
                fatal(
                    b"client click deadline registration failed\0"
                        .as_ptr()
                        .cast(),
                )
            });
        }
    }
    key = key_code_special::KEYC_UNKNOWN.0 as key_code;
    if r#type.0 != key_code_type::KEYC_TYPE_MOUSEDRAG.0
        && r#type.0 != key_code_type::KEYC_TYPE_WHEELUP.0
        && r#type.0 != key_code_type::KEYC_TYPE_WHEELDOWN.0
        && r#type.0 != key_code_type::KEYC_TYPE_DOUBLECLICK.0
        && r#type.0 != key_code_type::KEYC_TYPE_TRIPLECLICK.0
        && (*c).tty.mouse_drag_flag != 0 as ::core::ffi::c_int
    {
        if (*c).tty.mouse_drag_release.is_some() {
            (*c).tty
                .mouse_drag_release
                .expect("non-null function pointer")(c, m);
        }
        (*c).tty.mouse_drag_update = None;
        (*c).tty.mouse_drag_release = None;
        (*c).tty.mouse_scrolling_flag = 0 as ::core::ffi::c_int;
        r#type = key_code_type::KEYC_TYPE_MOUSEDRAGEND;
        (*c).tty.mouse_drag_flag = 0 as ::core::ffi::c_int;
        (*c).tty.mouse_slider_mpos = -1 as ::core::ffi::c_int;
        (*c).tty.mouse_last_pane = -1 as ::core::ffi::c_int;
    }
    if r#type.0 == key_code_type::KEYC_TYPE_MOUSEMOVE.0
        && loc.0 == key_code_mouse_location::KEYC_MOUSE_LOCATION_PANE.0
    {
        key = key_code_special::KEYC_MOUSEMOVE_PANE.0 as key_code;
        if !wp.is_null()
            && wp != (*w).active
            && options_get_number(
                (*s).options,
                b"focus-follows-mouse\0".as_ptr() as *const ::core::ffi::c_char,
            ) != 0
        {
            window_redraw_active_switch(w, wp);
            window_set_active_pane(w, wp, 1 as ::core::ffi::c_int);
            server_redraw_window_borders(w);
            server_status_window(w);
        }
    }
    if r#type.0 == key_code_type::KEYC_TYPE_MOUSEDRAG.0 {
        if (*c).tty.mouse_drag_update.is_some() {
            key = key_code_special::KEYC_DRAGGING.0 as key_code;
        }
        if (*c).tty.mouse_drag_flag == 0 as ::core::ffi::c_int {
            (*c).tty.mouse_drag_x = px;
            (*c).tty.mouse_drag_y = py;
        }
        (*c).tty.mouse_drag_flag =
            (b & MOUSE_MASK_BUTTONS as u_int).wrapping_add(1 as u_int) as ::core::ffi::c_int;
        if lwp.is_null() {
            wp = window_get_active_at(w, px, py);
            lwp = wp;
            if !wp.is_null() {
                (*c).tty.mouse_last_pane = (*wp).id.get() as ::core::ffi::c_int;
            }
        }
        if (*c).tty.mouse_scrolling_flag == 0 as ::core::ffi::c_int
            && loc.0 == key_code_mouse_location::KEYC_MOUSE_LOCATION_SCROLLBAR_SLIDER.0
        {
            (*c).tty.mouse_scrolling_flag = 1 as ::core::ffi::c_int;
            if (*m).statusat == 0 as ::core::ffi::c_int {
                (*c).tty.mouse_slider_mpos =
                    sl_mpos.wrapping_add((*m).statuslines) as ::core::ffi::c_int;
            } else {
                (*c).tty.mouse_slider_mpos = sl_mpos as ::core::ffi::c_int;
            }
        }
    }
    if key == key_code_special::KEYC_UNKNOWN.0 as key_code {
        if b & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_1 as u_int {
            bn = 1 as u_int;
        } else if b & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_2 as u_int {
            bn = 2 as u_int;
        } else if b & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_3 as u_int {
            bn = 3 as u_int;
        } else if b & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_6 as u_int {
            bn = 6 as u_int;
        } else if b & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_7 as u_int {
            bn = 7 as u_int;
        } else if b & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_8 as u_int {
            bn = 8 as u_int;
        } else if b & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_9 as u_int {
            bn = 9 as u_int;
        } else if b & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_10 as u_int {
            bn = 10 as u_int;
        } else if b & MOUSE_MASK_BUTTONS as u_int == MOUSE_BUTTON_11 as u_int {
            bn = 11 as u_int;
        } else {
            bn = 0 as u_int;
        }
        key = ((r#type.0 as ::core::ffi::c_ulonglong) << 32 as ::core::ffi::c_int
            | (bn as ::core::ffi::c_ulonglong) << KEYC_MOUSE_BUTTON_SHIFT
            | (loc.0 as ::core::ffi::c_ulonglong) << KEYC_MOUSE_LOCATION_SHIFT)
            as key_code;
    }
    if b & MOUSE_MASK_META as u_int != 0 {
        key |= KEYC_META;
    }
    if b & MOUSE_MASK_CTRL as u_int != 0 {
        key |= KEYC_CTRL;
    }
    if b & MOUSE_MASK_SHIFT as u_int != 0 {
        key |= KEYC_SHIFT;
    }
    if log_get_level() != 0 as ::core::ffi::c_int {
        log_debug(
            b"mouse key is %s\0".as_ptr() as *const ::core::ffi::c_char,
            key_string_lookup_key(key, 1 as ::core::ffi::c_int),
        );
    }
    return key;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_update_theme_colours(mut c: *mut client) {
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut value: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut theme: client_theme = client_theme::THEME_UNKNOWN;
    let mut expanded: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    let mut colour: ::core::ffi::c_int = 0;
    let mut option: ::core::ffi::c_int = 0;
    if c.is_null() {
        return;
    }
    option = options_get_number(
        global_options,
        b"theme\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    if option == 1 as ::core::ffi::c_int {
        i = 0 as u_int;
        while i < COLOUR_THEME_COUNT as u_int {
            (*c).theme_colours[i as usize] = colour_theme_terminal_colour(i);
            i = i.wrapping_add(1);
        }
        return;
    }
    ft = format_create_no_jobs(
        c,
        ::core::ptr::null_mut::<cmdq_item>(),
        FORMAT_NONE,
        FORMAT_NOJOBS,
    );
    format_defaults(
        ft,
        c,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    theme = (*c).theme;
    if theme.0 == client_theme::THEME_UNKNOWN.0 {
        theme = colour_totheme((*c).tty.bg);
    }
    if option == 2 as ::core::ffi::c_int {
        theme = client_theme::THEME_LIGHT;
    } else if option == 3 as ::core::ffi::c_int {
        theme = client_theme::THEME_DARK;
    }
    i = 0 as u_int;
    while i < COLOUR_THEME_COUNT as u_int {
        (*c).theme_colours[i as usize] = 8 as ::core::ffi::c_int;
        name = colour_theme_option(i, theme);
        if !name.is_null() {
            value = options_get_string(global_options, name);
            expanded = format_expand(ft, value);
            colour = colour_fromstring(expanded);
            free(expanded as *mut ::core::ffi::c_void);
            if !(colour == -1 as ::core::ffi::c_int || colour & COLOUR_FLAG_THEME != 0) {
                (*c).theme_colours[i as usize] = colour;
            }
        }
        i = i.wrapping_add(1);
    }
    format_free(ft);
}
unsafe extern "C" fn server_client_is_bracket_paste(
    mut c: *mut client,
    mut key: key_code,
) -> ::core::ffi::c_int {
    if key & KEYC_MASK_KEY == key_code_special::KEYC_PASTE_START.0 as ::core::ffi::c_ulonglong {
        (*c).flags = ((*c).flags as ::core::ffi::c_ulonglong | CLIENT_BRACKETPASTING) as uint64_t;
        (*c).paste_time = current_time;
        log_debug(
            b"%s: bracket paste on\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        return 0 as ::core::ffi::c_int;
    }
    if key & KEYC_MASK_KEY == key_code_special::KEYC_PASTE_END.0 as ::core::ffi::c_ulonglong {
        (*c).flags = ((*c).flags as ::core::ffi::c_ulonglong & !CLIENT_BRACKETPASTING) as uint64_t;
        log_debug(
            b"%s: bracket paste off\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        return 0 as ::core::ffi::c_int;
    }
    return ((*c).flags as ::core::ffi::c_ulonglong & CLIENT_BRACKETPASTING != 0)
        as ::core::ffi::c_int;
}
unsafe extern "C" fn server_client_is_assume_paste(mut c: *mut client) -> ::core::ffi::c_int {
    let mut s: *mut session = (*c).session;
    let mut tv: timeval = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut t: ::core::ffi::c_int = 0;
    if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_BRACKETPASTING != 0 {
        return 0 as ::core::ffi::c_int;
    }
    t = options_get_number(
        (*s).options,
        b"assume-paste-time\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    if t == 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    if tty_term_has((*c).tty.term, tty_code_code::TTYC_ENBP) != 0 {
        return 0 as ::core::ffi::c_int;
    }
    tv.tv_sec = (*c).activity_time.tv_sec - (*c).last_activity_time.tv_sec;
    tv.tv_usec = (*c).activity_time.tv_usec - (*c).last_activity_time.tv_usec;
    if tv.tv_usec < 0 as __suseconds_t {
        tv.tv_sec -= 1;
        tv.tv_usec += 1000000 as __suseconds_t;
    }
    if tv.tv_sec == 0 as __time_t && tv.tv_usec < (t * 1000 as ::core::ffi::c_int) as __suseconds_t
    {
        if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_ASSUMEPASTING != 0 {
            return 1 as ::core::ffi::c_int;
        }
        (*c).flags = ((*c).flags as ::core::ffi::c_ulonglong | CLIENT_ASSUMEPASTING) as uint64_t;
        (*c).paste_time = current_time;
        log_debug(
            b"%s: assume paste on\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        return 0 as ::core::ffi::c_int;
    }
    if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_ASSUMEPASTING != 0 {
        (*c).flags = ((*c).flags as ::core::ffi::c_ulonglong & !CLIENT_ASSUMEPASTING) as uint64_t;
        log_debug(
            b"%s: assume paste off\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn server_client_update_latest(mut c: *mut client) {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    if (*c).session.is_null() {
        return;
    }
    w = (*(*(*c).session).curw).window;
    if (*w).latest == c as *mut ::core::ffi::c_void {
        return;
    }
    (*w).latest = c as *mut ::core::ffi::c_void;
    if options_get_number(
        (*w).options,
        b"window-size\0".as_ptr() as *const ::core::ffi::c_char,
    ) == WINDOW_SIZE_LATEST as ::core::ffi::c_longlong
    {
        recalculate_size(w, 0 as ::core::ffi::c_int);
    }
    events_fire_client(b"client-active\0".as_ptr() as *const ::core::ffi::c_char, c);
}
unsafe extern "C" fn server_client_repeat_time(
    mut c: *mut client,
    mut bd: *mut key_binding,
) -> u_int {
    let mut s: *mut session = (*c).session;
    let mut repeat: u_int = 0;
    let mut initial: u_int = 0;
    if !(*bd).flags & KEY_BINDING_REPEAT != 0 {
        return 0 as u_int;
    }
    repeat = options_get_number(
        (*s).options,
        b"repeat-time\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    if repeat == 0 as u_int {
        return 0 as u_int;
    }
    if !(*c).flags & CLIENT_REPEAT as uint64_t != 0 || (*bd).key != (*c).last_key {
        initial = options_get_number(
            (*s).options,
            b"initial-repeat-time\0".as_ptr() as *const ::core::ffi::c_char,
        ) as u_int;
        if initial != 0 as u_int {
            repeat = initial;
        }
    }
    return repeat;
}
unsafe extern "C" fn server_client_handle_dead_key(
    mut wp: *mut window_pane,
    mut key: key_code,
) -> ::core::ffi::c_int {
    let mut remain_on_exit: ::core::ffi::c_int = 0;
    if wp.is_null()
        || !(*wp).flags & PANE_EXITED != 0
        || (key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
            || key & KEYC_MASK_TYPE
                >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
                && key & KEYC_MASK_TYPE
                    <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ulonglong)
                        << 32 as ::core::ffi::c_int)
        || key & KEYC_MASK_TYPE
            == (key_code_type::KEYC_TYPE_FUNCTION.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && (key & KEYC_MASK_KEY
                == key_code_special::KEYC_PASTE_START.0 as ::core::ffi::c_ulonglong
                || key & KEYC_MASK_KEY
                    == key_code_special::KEYC_PASTE_END.0 as ::core::ffi::c_ulonglong)
    {
        return 0 as ::core::ffi::c_int;
    }
    remain_on_exit = options_get_number(
        (*wp).options,
        b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    if remain_on_exit != 3 as ::core::ffi::c_int && remain_on_exit != 4 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    options_set_number(
        (*wp).options,
        b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_longlong,
    );
    server_destroy_pane(wp, 0 as ::core::ffi::c_int);
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn server_client_key_callback(
    mut item: *mut cmdq_item,
    mut data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut event: *mut key_event = data as *mut key_event;
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut ec: *mut client = (*event).client;
    let mut key: key_code = (*event).key;
    let mut m: *mut mouse_event = &raw mut (*event).m;
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    let mut table: *mut key_table = ::core::ptr::null_mut::<key_table>();
    let mut first: *mut key_table = ::core::ptr::null_mut::<key_table>();
    let mut bd: *mut key_binding = ::core::ptr::null_mut::<key_binding>();
    let mut repeat: u_int = 0;
    let mut flags: uint64_t = 0;
    let mut prefix_delay: uint64_t = 0;
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut key0: key_code = 0;
    let mut prefix: key_code = 0;
    let mut prefix2: key_code = 0;
    if !ec.is_null() {
        c = ec;
    } else {
        c = cmdq_get_client(item);
    }
    s = (*c).session;
    '_out: {
        if !(s.is_null() || (*c).flags & CLIENT_UNATTACHEDFLAGS as uint64_t != 0) {
            wl = (*s).curw;
            memcpy(
                &raw mut (*c).last_activity_time as *mut ::core::ffi::c_void,
                &raw mut (*c).activity_time as *const ::core::ffi::c_void,
                ::core::mem::size_of::<timeval>(),
            );
            if gettimeofday(&raw mut (*c).activity_time, NULL) != 0 as ::core::ffi::c_int {
                fatal(b"gettimeofday failed\0".as_ptr() as *const ::core::ffi::c_char);
            }
            session_update_activity(s, &raw mut (*c).activity_time);
            (*m).valid = 0 as ::core::ffi::c_int;
            if key == key_code_special::KEYC_MOUSE.0 as key_code
                || key == key_code_special::KEYC_DOUBLECLICK.0 as key_code
            {
                if (*c).flags & CLIENT_READONLY as uint64_t != 0 {
                    break '_out;
                } else {
                    key = server_client_check_mouse(c, event);
                    if key == key_code_special::KEYC_UNKNOWN.0 as key_code {
                        break '_out;
                    } else {
                        (*m).valid = 1 as ::core::ffi::c_int;
                        (*m).key = key;
                        if key & KEYC_MASK_KEY
                            == key_code_special::KEYC_DRAGGING.0 as ::core::ffi::c_ulonglong
                        {
                            (*c).tty
                                .mouse_drag_update
                                .expect("non-null function pointer")(
                                c, m
                            );
                            break '_out;
                        } else {
                            (*event).key = key;
                        }
                    }
                }
            }
            if !(key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
                || key & KEYC_MASK_TYPE
                    >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ulonglong)
                        << 32 as ::core::ffi::c_int
                    && key & KEYC_MASK_TYPE
                        <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                            as ::core::ffi::c_ulonglong)
                            << 32 as ::core::ffi::c_int)
                || cmd_find_from_mouse(&raw mut fs, m, 0 as ::core::ffi::c_int)
                    != 0 as ::core::ffi::c_int
            {
                cmd_find_from_client(&raw mut fs, c, 0 as ::core::ffi::c_int);
            }
            wp = fs.wp;
            '_forward_key: {
                if !((key & KEYC_MASK_KEY
                    == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
                    || key & KEYC_MASK_TYPE
                        >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                            as ::core::ffi::c_ulonglong)
                            << 32 as ::core::ffi::c_int
                        && key & KEYC_MASK_TYPE
                            <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                                as ::core::ffi::c_ulonglong)
                                << 32 as ::core::ffi::c_int)
                    && options_get_number(
                        (*s).options,
                        b"mouse\0".as_ptr() as *const ::core::ffi::c_char,
                    ) == 0)
                {
                    if server_client_is_bracket_paste(c, key) == 0 {
                        if !(!(key & KEYC_MASK_KEY
                            == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
                            || key & KEYC_MASK_TYPE
                                >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                                    as ::core::ffi::c_ulonglong)
                                    << 32 as ::core::ffi::c_int
                                && key & KEYC_MASK_TYPE
                                    <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                                        as ::core::ffi::c_ulonglong)
                                        << 32 as ::core::ffi::c_int)
                            && key != key_code_special::KEYC_FOCUS_IN.0 as key_code
                            && key != key_code_special::KEYC_FOCUS_OUT.0 as key_code
                            && !key & KEYC_SENT != 0
                            && server_client_is_assume_paste(c) != 0)
                        {
                            if !wp.is_null()
                                && (*wp).flags & PANE_CAPTUREALLKEYS != 0
                                && !(*wp).flags & PANE_EXITED != 0
                                && !(key & KEYC_MASK_KEY
                                    == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
                                    || key & KEYC_MASK_TYPE
                                        >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0
                                            as ::core::ffi::c_int
                                            as ::core::ffi::c_ulonglong)
                                            << 32 as ::core::ffi::c_int
                                        && key & KEYC_MASK_TYPE
                                            <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0
                                                as ::core::ffi::c_int
                                                as ::core::ffi::c_ulonglong)
                                                << 32 as ::core::ffi::c_int)
                                && (*wp).modes.tqh_first.is_null()
                            {
                                break '_forward_key;
                            } else if key == key_code_special::KEYC_FOCUS_IN.0 as key_code
                                || key == key_code_special::KEYC_FOCUS_OUT.0 as key_code
                            {
                                break '_forward_key;
                            } else {
                                if server_client_is_default_key_table(c, (*c).keytable) != 0
                                    && !wp.is_null()
                                    && {
                                        wme = (*wp).modes.tqh_first;
                                        !wme.is_null()
                                    }
                                    && (*(*wme).mode).key_table.is_some()
                                {
                                    table = key_bindings_get_table(
                                        (*(*wme).mode)
                                            .key_table
                                            .expect("non-null function pointer")(
                                            wme
                                        ),
                                        1 as ::core::ffi::c_int,
                                    );
                                } else {
                                    table = (*c).keytable;
                                }
                                first = table;
                                loop {
                                    prefix = options_get_number(
                                        (*s).options,
                                        b"prefix\0".as_ptr() as *const ::core::ffi::c_char,
                                    ) as key_code;
                                    prefix2 = options_get_number(
                                        (*s).options,
                                        b"prefix2\0".as_ptr() as *const ::core::ffi::c_char,
                                    ) as key_code;
                                    key0 =
                                        (key & (KEYC_MASK_KEY | KEYC_MASK_MODIFIERS)) as key_code;
                                    if (key0 == prefix & (KEYC_MASK_KEY | KEYC_MASK_MODIFIERS)
                                        || key0 == prefix2 & (KEYC_MASK_KEY | KEYC_MASK_MODIFIERS))
                                        && strcmp(
                                            (*table).name,
                                            b"prefix\0".as_ptr() as *const ::core::ffi::c_char,
                                        ) != 0 as ::core::ffi::c_int
                                    {
                                        server_client_set_key_table(
                                            c,
                                            b"prefix\0".as_ptr() as *const ::core::ffi::c_char,
                                        );
                                        server_status_client(c);
                                        break '_out;
                                    } else {
                                        flags = (*c).flags;
                                        loop {
                                            if wp.is_null() {
                                                log_debug(
                                                    b"key table %s (no pane)\0".as_ptr()
                                                        as *const ::core::ffi::c_char,
                                                    (*table).name,
                                                );
                                            } else {
                                                log_debug(
                                                    b"key table %s (pane %%%u)\0".as_ptr()
                                                        as *const ::core::ffi::c_char,
                                                    (*table).name,
                                                    (*wp).id.get(),
                                                );
                                            }
                                            if (*c).flags & CLIENT_REPEAT as uint64_t != 0 {
                                                log_debug(b"currently repeating\0".as_ptr()
                                                    as *const ::core::ffi::c_char);
                                            }
                                            bd = key_bindings_get(table, key0);
                                            prefix_delay = options_get_number(
                                                global_options,
                                                b"prefix-timeout\0".as_ptr()
                                                    as *const ::core::ffi::c_char,
                                            )
                                                as uint64_t;
                                            if prefix_delay > 0 as uint64_t
                                                && strcmp(
                                                    (*table).name,
                                                    b"prefix\0".as_ptr()
                                                        as *const ::core::ffi::c_char,
                                                ) == 0 as ::core::ffi::c_int
                                                && server_client_key_table_activity_diff(c)
                                                    > prefix_delay
                                            {
                                                if !bd.is_null()
                                                    && (*c).flags & CLIENT_REPEAT as uint64_t != 0
                                                    && (*bd).flags & KEY_BINDING_REPEAT != 0
                                                {
                                                    log_debug(
                                                    b"prefix timeout ignored, repeat is active\0".as_ptr()
                                                        as *const ::core::ffi::c_char,
                                                );
                                                } else {
                                                    log_debug(
                                                        b"prefix timeout exceeded\0".as_ptr()
                                                            as *const ::core::ffi::c_char,
                                                    );
                                                    server_client_set_key_table(
                                                        c,
                                                        ::core::ptr::null::<::core::ffi::c_char>(),
                                                    );
                                                    table = (*c).keytable;
                                                    first = table;
                                                    server_status_client(c);
                                                    break;
                                                }
                                            }
                                            if !bd.is_null() {
                                                if (*c).flags & CLIENT_REPEAT as uint64_t != 0
                                                    && !(*bd).flags & KEY_BINDING_REPEAT != 0
                                                {
                                                    log_debug(
                                                        b"found in key table %s (not repeating)\0"
                                                            .as_ptr()
                                                            as *const ::core::ffi::c_char,
                                                        (*table).name,
                                                    );
                                                    server_client_set_key_table(
                                                        c,
                                                        ::core::ptr::null::<::core::ffi::c_char>(),
                                                    );
                                                    table = (*c).keytable;
                                                    first = table;
                                                    (*c).flags &= !CLIENT_REPEAT as uint64_t;
                                                    server_status_client(c);
                                                    break;
                                                } else {
                                                    log_debug(
                                                        b"found in key table %s\0".as_ptr()
                                                            as *const ::core::ffi::c_char,
                                                        (*table).name,
                                                    );
                                                    (*table).references =
                                                        (*table).references.wrapping_add(1);
                                                    repeat = server_client_repeat_time(c, bd);
                                                    if repeat != 0 as u_int {
                                                        (*c).flags |= CLIENT_REPEAT as uint64_t;
                                                        (*c).last_key = (*bd).key;
                                                        let (core, key) = server_client_core(c);
                                                        core.try_arm(
                                                            DeadlineOwner::Client(key),
                                                            DeadlineKind::ClientKeyRepeat,
                                                            (*c)
                                                                .repeat_deadline_order
                                                                .expect("client missing repeat deadline order"),
                                                            Instant::now()
                                                                + Duration::from_millis(u64::from(repeat)),
                                                        )
                                                        .unwrap_or_else(|_| {
                                                            fatal(
                                                                b"client repeat deadline registration failed\0"
                                                                    .as_ptr()
                                                                    .cast(),
                                                            )
                                                        });
                                                    } else {
                                                        (*c).flags &= !CLIENT_REPEAT as uint64_t;
                                                        server_client_set_key_table(
                                                            c,
                                                            ::core::ptr::null::<::core::ffi::c_char>(
                                                            ),
                                                        );
                                                    }
                                                    server_status_client(c);
                                                    key_bindings_dispatch(
                                                        bd,
                                                        item,
                                                        c,
                                                        event,
                                                        &raw mut fs,
                                                    );
                                                    key_bindings_unref_table(table);
                                                    break '_out;
                                                }
                                            } else if key0
                                                != key_code_special::KEYC_ANY.0 as key_code
                                            {
                                                key0 = key_code_special::KEYC_ANY.0 as key_code;
                                            } else {
                                                if key
                                                == key_code_special::KEYC_MOUSEMOVE_PANE.0 as key_code
                                                || key
                                                    == key_code_special::KEYC_MOUSEMOVE_STATUS.0 as key_code
                                                || key
                                                    == key_code_special::KEYC_MOUSEMOVE_STATUS_LEFT.0
                                                        as key_code
                                                || key
                                                    == key_code_special::KEYC_MOUSEMOVE_STATUS_RIGHT.0
                                                        as key_code
                                                || key
                                                    == key_code_special::KEYC_MOUSEMOVE_STATUS_DEFAULT.0
                                                        as key_code
                                                || key
                                                    == key_code_special::KEYC_MOUSEMOVE_BORDER.0 as key_code
                                            {
                                                break '_forward_key;
                                            }
                                                log_debug(
                                                    b"not found in key table %s\0".as_ptr()
                                                        as *const ::core::ffi::c_char,
                                                    (*table).name,
                                                );
                                                if server_client_is_default_key_table(c, table) == 0
                                                    || (*c).flags & CLIENT_REPEAT as uint64_t != 0
                                                {
                                                    log_debug(b"trying in root table\0".as_ptr()
                                                        as *const ::core::ffi::c_char);
                                                    server_client_set_key_table(
                                                        c,
                                                        ::core::ptr::null::<::core::ffi::c_char>(),
                                                    );
                                                    table = (*c).keytable;
                                                    if (*c).flags & CLIENT_REPEAT as uint64_t != 0 {
                                                        first = table;
                                                    }
                                                    (*c).flags &= !CLIENT_REPEAT as uint64_t;
                                                    server_status_client(c);
                                                    break;
                                                } else {
                                                    if !(first != table
                                                        && !flags & CLIENT_REPEAT as uint64_t != 0)
                                                    {
                                                        break '_forward_key;
                                                    }
                                                    server_client_set_key_table(
                                                        c,
                                                        ::core::ptr::null::<::core::ffi::c_char>(),
                                                    );
                                                    server_status_client(c);
                                                    break '_out;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if (*c).flags & CLIENT_READONLY as uint64_t != 0 {
                        break '_out;
                    } else {
                        if !(*event).buf.is_null() {
                            window_pane_paste(wp, key, (*event).buf, (*event).len);
                        }
                        key = key_code_special::KEYC_NONE.0 as key_code;
                        break '_out;
                    }
                }
            }
            if server_client_handle_dead_key(wp, key) == 0 {
                if (*c).flags & CLIENT_READONLY as uint64_t == 0 {
                    if !wp.is_null() {
                        window_pane_key(wp, c, s, wl, key, m);
                    }
                }
            }
        }
    }
    if !s.is_null() && key != key_code_special::KEYC_FOCUS_OUT.0 as key_code {
        server_client_update_latest(c);
    }
    if !ec.is_null() {
        server_client_unref(ec);
    }
    free((*event).buf as *mut ::core::ffi::c_void);
    free(event as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn server_client_handle_menu_key(
    mut c: *mut client,
    mut event: *mut key_event,
) -> ::core::ffi::c_int {
    let mut w: *mut window = (*(*(*c).session).curw).window;
    let mut new_event: key_event = key_event {
        client: ::core::ptr::null_mut::<client>(),
        key: 0,
        m: mouse_event {
            valid: 0,
            ignore: 0,
            key: 0,
            statusat: 0,
            statuslines: 0,
            x: 0,
            y: 0,
            b: 0,
            lx: 0,
            ly: 0,
            lb: 0,
            ox: 0,
            oy: 0,
            s: 0,
            w: 0,
            wp: 0,
            sgr_type: 0,
            sgr_b: 0,
        },
        buf: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        len: 0,
    };
    let mut m: *mut mouse_event = ::core::ptr::null_mut::<mouse_event>();
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if (*w).menu.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    memcpy(
        &raw mut new_event as *mut ::core::ffi::c_void,
        event as *const ::core::ffi::c_void,
        ::core::mem::size_of::<key_event>(),
    );
    if (*event).key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
        || (*event).key & KEYC_MASK_TYPE
            >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && (*event).key & KEYC_MASK_TYPE
                <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
    {
        m = &raw mut new_event.m;
        (*m).statusat = status_at_line(c);
        (*m).statuslines = status_line_size(c);
        tty_window_offset(
            &raw mut (*c).tty,
            &raw mut ox,
            &raw mut oy,
            &raw mut sx,
            &raw mut sy,
        );
        (*m).x = (*m).x.wrapping_add(ox);
        if (*m).statusat == 0 as ::core::ffi::c_int {
            if (*m).y < (*m).statuslines {
                (*m).y = UINT_MAX as u_int;
                (*m).x = (*m).y;
            } else {
                (*m).y = (*m).y.wrapping_sub((*m).statuslines).wrapping_add(oy);
            }
        } else if (*m).statusat > 0 as ::core::ffi::c_int && (*m).y >= (*m).statusat as u_int {
            (*m).y = UINT_MAX as u_int;
            (*m).x = (*m).y;
        } else {
            (*m).y = (*m).y.wrapping_add(oy);
        }
    }
    if menu_key(c, (*w).menu, &raw mut new_event) == 1 as ::core::ffi::c_int {
        menu_close(w);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn server_client_handle_key0(
    mut c: *mut client,
    mut event: *mut key_event,
    mut after: *mut cmdq_item,
    mut next: *mut *mut cmdq_item,
) -> ::core::ffi::c_int {
    let mut s: *mut session = (*c).session;
    let mut item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if s.is_null() || (*c).flags & CLIENT_UNATTACHEDFLAGS as uint64_t != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*event).key == key_code_special::KEYC_REPORT_LIGHT_THEME.0 as key_code {
        server_client_report_theme(c, client_theme::THEME_LIGHT);
        return 0 as ::core::ffi::c_int;
    }
    if (*event).key == key_code_special::KEYC_REPORT_DARK_THEME.0 as key_code {
        server_client_report_theme(c, client_theme::THEME_DARK);
        return 0 as ::core::ffi::c_int;
    }
    if !(*c).flags & CLIENT_READONLY as uint64_t != 0 {
        if (*c).message_string.is_some() {
            if (*c).message_ignore_keys != 0 {
                return 0 as ::core::ffi::c_int;
            }
            status_message_clear(c);
        }
        if (*c).overlay_key.is_some() {
            match (*c).overlay_key.expect("non-null function pointer")(c, (*c).overlay_data, event)
            {
                0 => return 0 as ::core::ffi::c_int,
                1 => {
                    server_client_clear_overlay(c);
                    return 0 as ::core::ffi::c_int;
                }
                _ => {}
            }
        }
        server_client_clear_overlay(c);
        wp = (*(*(*s).curw).window).active;
        if server_client_handle_dead_key(wp, (*event).key) != 0 {
            return 0 as ::core::ffi::c_int;
        }
        if !wp.is_null()
            && wp == (*(*wp).window).modal
            && (*wp).flags & PANE_CLOSEONCANCEL != 0
            && ((*event).key == '\u{1b}' as key_code
                || (*event).key == 'c' as ::core::ffi::c_ulonglong | KEYC_CTRL)
        {
            server_kill_pane(wp);
            return 0 as ::core::ffi::c_int;
        }
        if !wp.is_null()
            && (*wp).flags & PANE_CAPTUREALLKEYS != 0
            && (*wp).modes.tqh_first.is_null()
            && !((*event).key & KEYC_MASK_KEY
                == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
                || (*event).key & KEYC_MASK_TYPE
                    >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                        as ::core::ffi::c_ulonglong)
                        << 32 as ::core::ffi::c_int
                    && (*event).key & KEYC_MASK_TYPE
                        <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                            as ::core::ffi::c_ulonglong)
                            << 32 as ::core::ffi::c_int)
        {
            if !(*wp).flags & PANE_EXITED != 0 {
                window_pane_key(wp, c, s, (*s).curw, (*event).key, &raw mut (*event).m);
                return 0 as ::core::ffi::c_int;
            }
        }
        if server_client_handle_menu_key(c, event) != 0 {
            return 0 as ::core::ffi::c_int;
        }
        if !(*c).prompt.is_null() {
            match status_prompt_key(c, (*event).key, &raw mut (*event).m) {
                prompt_key_result::PROMPT_KEY_HANDLED | prompt_key_result::PROMPT_KEY_CLOSE => {
                    return 0 as ::core::ffi::c_int;
                }
                prompt_key_result::PROMPT_KEY_NOT_HANDLED
                | prompt_key_result::PROMPT_KEY_MOVE
                | _ => {}
            }
        }
        wp = (*(*(*s).curw).window).active;
        if wp.is_null() || window_pane_has_prompt(wp) == 0 {
            wp = (*(*(*s).curw).window).panes.tqh_first;
            while !wp.is_null() {
                if window_pane_has_prompt(wp) != 0 && window_pane_is_visible(wp) != 0 {
                    break;
                }
                wp = (*wp).entry.tqe_next;
            }
        }
        if !wp.is_null() && window_pane_has_prompt(wp) != 0 && window_pane_is_visible(wp) != 0 {
            match window_pane_prompt_key(wp, c, (*event).key, &raw mut (*event).m) {
                prompt_key_result::PROMPT_KEY_HANDLED
                | prompt_key_result::PROMPT_KEY_CLOSE
                | prompt_key_result::PROMPT_KEY_MOVE => return 0 as ::core::ffi::c_int,
                prompt_key_result::PROMPT_KEY_NOT_HANDLED => {
                    if (*event).key & KEYC_MASK_KEY
                        == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
                        || (*event).key & KEYC_MASK_TYPE
                            >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                                as ::core::ffi::c_ulonglong)
                                << 32 as ::core::ffi::c_int
                            && (*event).key & KEYC_MASK_TYPE
                                <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                                    as ::core::ffi::c_ulonglong)
                                    << 32 as ::core::ffi::c_int
                    {
                        return 0 as ::core::ffi::c_int;
                    }
                }
                _ => {}
            }
        }
    }
    item = cmdq_get_callback1(
        b"server_client_key_callback\0".as_ptr() as *const ::core::ffi::c_char,
        Some(
            server_client_key_callback
                as unsafe extern "C" fn(
                    *mut cmdq_item,
                    *mut ::core::ffi::c_void,
                    &mut crate::app::driver::IoContext<'_>,
                ) -> cmd_retval,
        ),
        event as *mut ::core::ffi::c_void,
    );
    if !after.is_null() {
        (*event).client = c as *mut client;
        (*c).references += 1;
        item = cmdq_insert_after(after, item);
        if !next.is_null() {
            *next = item;
        }
        return 1 as ::core::ffi::c_int;
    }
    cmdq_append(c, item);
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_handle_key(
    mut c: *mut client,
    mut event: *mut key_event,
) -> ::core::ffi::c_int {
    return server_client_handle_key0(
        c,
        event,
        ::core::ptr::null_mut::<cmdq_item>(),
        ::core::ptr::null_mut::<*mut cmdq_item>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_handle_key_after(
    mut c: *mut client,
    mut event: *mut key_event,
    mut after: *mut cmdq_item,
    mut next: *mut *mut cmdq_item,
) -> ::core::ffi::c_int {
    return server_client_handle_key0(c, event, after, next);
}
pub(crate) unsafe fn server_client_dispatch_tty(driver: &mut crate::app::driver::RoleDriver) {
    driver.dispatch_tty_turn(|_io, event| unsafe {
        let source = match &event {
            TtyDriverEvent::Input { source, .. }
            | TtyDriverEvent::Ack { source, .. }
            | TtyDriverEvent::Terminal { source, .. } => *source,
        };
        let mut client = server_clients.tqh_first;
        while !client.is_null() && (*(*client).tty.native).source != Some(source) {
            client = (*client).entry.tqe_next;
        }
        if client.is_null() {
            return;
        }
        let tty = &raw mut (*client).tty;
        match event {
            TtyDriverEvent::Input { bytes, .. } => {
                if crate::terminal::tty_keys::tty_keys_feed(tty, &bytes).is_err() {
                    fatal(b"out of memory\0".as_ptr().cast());
                }
            }
            TtyDriverEvent::Ack { bytes, .. } => {
                if (*client).redraw != 0 {
                    (*client).redraw = (*client).redraw.saturating_sub(bytes);
                } else {
                    let _ = tty_block_maybe(tty);
                }
            }
            TtyDriverEvent::Terminal { cause, .. } => {
                if !matches!(cause, TtyTerminalCause::Cancelled)
                    && (*(*tty).native).requested_stop.is_none()
                {
                    server_client_lost(client);
                }
            }
        }
    });
}

pub(crate) unsafe fn server_client_loop(driver: &mut crate::app::driver::RoleDriver) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    driver.dispatch_deadline_turn(|io, due| unsafe {
        match due.owner {
            crate::runtime::deadline::DeadlineOwner::Tty { resource, epoch } => {
                let mut client = server_clients.tqh_first;
                while !client.is_null() {
                    if (*(*client).tty.native).resource == Some(resource)
                        && (*(*client).tty.native)
                            .source
                            .is_some_and(|source| source.epoch() == epoch)
                    {
                        tty_handle_deadline(&raw mut (*client).tty, due);
                        break;
                    }
                    client = (*client).entry.tqe_next;
                }
            }
            crate::runtime::deadline::DeadlineOwner::Input(_) => {
                input_handle_deadline(io.core_handle(), due);
            }
            DeadlineOwner::Client(key) => {
                let client = io.core_handle().with_registry(|registry| registry.client(key));
                if let Some(client) = client {
                    match due.kind {
                        DeadlineKind::ClientOverlay
                        | DeadlineKind::ClientKeyRepeat
                        | DeadlineKind::ClientClick
                        | DeadlineKind::ClientExit => {
                            server_client_handle_deadline(client.as_ptr(), due)
                        }
                        DeadlineKind::ClientStatus | DeadlineKind::ClientMessage => {
                            status_handle_deadline(client.as_ptr(), due)
                        }
                        DeadlineKind::ClientFormatCycle => {
                            crate::format::format_handle_cycle_due(client.as_ptr(), due)
                        }
                        _ => {}
                    }
                }
            }
            DeadlineOwner::Session(key) => {
                let session = io.core_handle().with_registry(|registry| {
                    registry.session_mut(key).map(|session| session as *mut session)
                });
                if let Some(session) = session {
                    crate::mux::session::session_handle_deadline(session, due);
                }
            }
            DeadlineOwner::Window(key) => {
                let window = io.core_handle().with_registry(|registry| {
                    registry.window_mut(key).map(|window| window as *mut window)
                });
                if let Some(window) = window {
                    match due.kind {
                        DeadlineKind::WindowSilenceAlert => crate::mux::alerts::alerts_handle_silence_due(window, due),
                        DeadlineKind::WindowName => crate::mux::names::names_handle_due(window, due),
                        DeadlineKind::WindowOffset => crate::terminal::screen_write::screen_write_handle_offset_due(window, due),
                        _ => {}
                    }
                }
            }
            DeadlineOwner::Pane(key) => {
                let pane = io.core_handle().with_registry(|registry| {
                    registry.pane_mut(key).map(|pane| pane as *mut window_pane)
                });
                if let Some(pane) = pane {
                    match due.kind {
                        DeadlineKind::PaneResize => server_client_handle_resize_due(pane, due),
                        DeadlineKind::PaneSynchronizedOutput => crate::terminal::screen_write::screen_write_handle_synchronized_output_due(pane, due),
                        DeadlineKind::PaneScrollbar => crate::mux::window::window_pane_handle_scrollbar_due(pane, due),
                        _ => {}
                    }
                }
            }
            DeadlineOwner::Role if due.kind == DeadlineKind::AlertsDispatch => {
                crate::mux::alerts::alerts_handle_dispatch_due(due);
            }
            DeadlineOwner::Role if due.kind == DeadlineKind::ServerTidy => {
                crate::app::server::server_handle_tidy_due(io.core_handle());
            }
            DeadlineOwner::Role if due.kind == DeadlineKind::Redraw => {
                server_client_handle_redraw_due(due);
            }
            DeadlineOwner::RunShell(_) => {
                crate::command::cmd_run_shell::cmd_run_shell_handle_deadline(io, due);
            }
            DeadlineOwner::Monitor(_) => {
                crate::events::monitor::monitor_handle_deadline(io, due);
            }
            DeadlineOwner::UiMode { pane: key, instance } => {
                let pane = io.core_handle().with_registry(|registry| {
                    registry.pane_mut(key).map(|pane| pane as *mut window_pane)
                });
                if let Some(pane) = pane {
                    let mut mode = (*pane).modes.tqh_first;
                    while !mode.is_null() {
                        if (*mode).instance == Some(instance) {
                            match due.kind {
                                DeadlineKind::WindowClock => crate::ui::window_clock::window_clock_handle_deadline(mode, due),
                                DeadlineKind::DisplayPanes => crate::ui::window_panes::window_panes_handle_deadline(mode, due),
                                DeadlineKind::CopyDrag | DeadlineKind::CopyRefresh => crate::ui::window_copy::window_copy_handle_deadline(mode, due),
                                _ => {}
                            }
                            break;
                        }
                        mode = (*mode).entry.tqe_next;
                    }
                }
            }
            _ => {}
        }
    });
    w = windows_RB_MINMAX(&raw mut windows, RB_NEGINF);
    while !w.is_null() {
        server_client_check_window_resize(w);
        w = windows_RB_NEXT(w);
    }
    w = windows_RB_MINMAX(&raw mut windows, RB_NEGINF);
    while !w.is_null() {
        wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            if (*wp).flags & PANE_STYLECHANGED != 0 {
                wme = (*wp).modes.tqh_first;
                if !wme.is_null() && (*(*wme).mode).style_changed.is_some() {
                    (*(*wme).mode)
                        .style_changed
                        .expect("non-null function pointer")(wme);
                }
            }
            wp = (*wp).entry.tqe_next;
        }
        w = windows_RB_NEXT(w);
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        let next = (*c).entry.tqe_next;
        if (*c).flags & CLIENT_TERMINAL as uint64_t != 0 {
            match tty_drive(&raw mut (*c).tty, driver) {
                crate::terminal::tty::TtyDriveOutcome::Suspended => {
                    (*c).flags |= CLIENT_SUSPENDED as uint64_t;
                    if let Some(command) = (*(*c).tty.native).pending_lock.take() {
                        proc_send(
                            (*c).peer,
                            msgtype::MSG_LOCK,
                            -1,
                            command.as_ptr().cast(),
                            command.len(),
                        );
                    } else {
                        proc_send((*c).peer, msgtype::MSG_SUSPEND, -1, ::core::ptr::null(), 0);
                    }
                }
                crate::terminal::tty::TtyDriveOutcome::Closed { notify_peer } => {
                    if notify_peer {
                        proc_send((*c).peer, msgtype::MSG_EXITED, -1, ::core::ptr::null(), 0);
                    }
                    if (*c).flags & CLIENT_DEAD as uint64_t != 0 {
                        server_client_lost_finish(c);
                        c = next;
                        continue;
                    }
                }
                crate::terminal::tty::TtyDriveOutcome::None => {}
            }
        }
        server_client_check_exit(c, 0 as ::core::ffi::c_int);
        if !(*c).session.is_null() && !(*(*c).session).curw.is_null() {
            server_client_check_modes(c);
            server_client_check_redraw(c);
            server_client_reset_state(c);
            if (*c).flags & (CLIENT_TERMINAL | CLIENT_CONTROL) as uint64_t
                == CLIENT_TERMINAL as uint64_t
            {
                tty_submit_output(&raw mut (*c).tty);
            }
        }
        c = next;
    }
    w = windows_RB_MINMAX(&raw mut windows, RB_NEGINF);
    while !w.is_null() {
        wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            if (*wp).fd != -1 as ::core::ffi::c_int {
                server_client_check_pane_resize(wp);
                server_client_check_pane_buffer(wp);
            }
            (*wp).flags &= !(PANE_REDRAW | PANE_REDRAWSCROLLBAR | PANE_ACTIVITY);
            wp = (*wp).entry.tqe_next;
        }
        check_window_name(w);
        w = windows_RB_NEXT(w);
    }
    w = windows_RB_MINMAX(&raw mut windows, RB_NEGINF);
    while !w.is_null() {
        wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            window_pane_send_theme_update(wp);
            wp = (*wp).entry.tqe_next;
        }
        w = windows_RB_NEXT(w);
    }
}
unsafe extern "C" fn server_client_check_window_resize(mut w: *mut window) {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if !(*w).flags & WINDOW_RESIZE != 0 {
        return;
    }
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        if (*(*wl).session).attached != 0 as u_int && (*(*wl).session).curw == wl {
            break;
        }
        wl = (*wl).wentry.tqe_next;
    }
    if wl.is_null() {
        return;
    }
    log_debug(
        b"%s: resizing window @%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_client_check_window_resize\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
    );
    resize_window(
        w,
        (*w).new_sx,
        (*w).new_sy,
        (*w).new_xpixel as ::core::ffi::c_int,
        (*w).new_ypixel as ::core::ffi::c_int,
    );
}
unsafe fn server_client_handle_resize_due(wp: *mut window_pane, due: DueDeadline) {
    let Some(key) = (*wp).key else {
        return;
    };
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneResize {
        return;
    }
    log_debug(
        b"%s: %%%u resize timer expired\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_client_handle_resize_due\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
    );
}
unsafe extern "C" fn server_client_check_pane_resize(mut wp: *mut window_pane) {
    let mut r: *mut window_pane_resize = ::core::ptr::null_mut::<window_pane_resize>();
    let mut first: *mut window_pane_resize = ::core::ptr::null_mut::<window_pane_resize>();
    let mut last: *mut window_pane_resize = ::core::ptr::null_mut::<window_pane_resize>();
    let mut delay = Duration::from_millis(250);
    if (*wp).resize_queue.tqh_first.is_null() {
        return;
    }
    let model = (*wp).model.expect("registered pane has no model handle");
    let key = (*wp).key.expect("registered pane has no model key");
    let owner = DeadlineOwner::Pane(key);
    if model.is_armed(owner, DeadlineKind::PaneResize) {
        return;
    }
    log_debug(
        b"%s: %%%u needs to be resized\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_client_check_pane_resize\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
    );
    r = (*wp).resize_queue.tqh_first;
    while !r.is_null() {
        log_debug(
            b"queued resize: %ux%u -> %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*r).osx,
            (*r).osy,
            (*r).sx,
            (*r).sy,
        );
        r = (*r).entry.tqe_next;
    }
    first = (*wp).resize_queue.tqh_first;
    last = *(*((*wp).resize_queue.tqh_last as *mut window_pane_resizes)).tqh_last;
    if first == last {
        window_pane_send_resize(wp, (*first).sx, (*first).sy);
        if !(*first).entry.tqe_next.is_null() {
            (*(*first).entry.tqe_next).entry.tqe_prev = (*first).entry.tqe_prev;
        } else {
            (*wp).resize_queue.tqh_last = (*first).entry.tqe_prev;
        }
        *(*first).entry.tqe_prev = (*first).entry.tqe_next;
        free(first as *mut ::core::ffi::c_void);
    } else if (*last).sx != (*first).osx || (*last).sy != (*first).osy {
        window_pane_send_resize(wp, (*last).sx, (*last).sy);
        window_pane_clear_resizes(wp, ::core::ptr::null_mut::<window_pane_resize>());
    } else {
        r = *(*((*last).entry.tqe_prev as *mut window_pane_resizes)).tqh_last;
        window_pane_send_resize(wp, (*r).sx, (*r).sy);
        window_pane_clear_resizes(wp, last);
        delay = Duration::from_millis(10);
    }
    let order = (*wp)
        .resize_deadline_order
        .expect("registered pane has no resize deadline order");
    model
        .try_arm(
            owner,
            DeadlineKind::PaneResize,
            order,
            Instant::now() + delay,
        )
        .unwrap_or_else(|_| fatal(b"out of memory\0".as_ptr().cast()));
}
unsafe extern "C" fn server_client_check_pane_buffer(mut wp: *mut window_pane) {
    let mut minimum: size_t = 0;
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut wpo: *mut window_pane_offset = ::core::ptr::null_mut::<window_pane_offset>();
    let mut off: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
    let mut flag: ::core::ffi::c_int = 0;
    let mut attached_clients: u_int = 0 as u_int;
    let mut new_size: size_t = 0;
    minimum = (*wp).offset.used;
    if (*wp).pipe_fd != -1 as ::core::ffi::c_int && (*wp).pipe_offset.used < minimum {
        minimum = (*wp).pipe_offset.used;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null() {
            attached_clients = attached_clients.wrapping_add(1);
            if !(*c).flags & CLIENT_CONTROL as uint64_t != 0 {
                off = 0 as ::core::ffi::c_int;
            } else {
                wpo = control_pane_offset(c, wp, &raw mut flag);
                if wpo.is_null() {
                    if flag == 0 {
                        off = 0 as ::core::ffi::c_int;
                    }
                } else {
                    if flag == 0 {
                        off = 0 as ::core::ffi::c_int;
                    }
                    window_pane_get_new_data(wp, wpo, &raw mut new_size);
                    log_debug(
                        b"%s: %s has %zu bytes used and %zu left for %%%u\0".as_ptr()
                            as *const ::core::ffi::c_char,
                        b"server_client_check_pane_buffer\0".as_ptr() as *const ::core::ffi::c_char,
                        (*c).name,
                        (*wpo).used.wrapping_sub((*wp).base_offset),
                        new_size,
                        (*wp).id.get(),
                    );
                    if (*wpo).used < minimum {
                        minimum = (*wpo).used;
                    }
                }
            }
        }
        c = (*c).entry.tqe_next;
    }
    if attached_clients == 0 as u_int {
        off = 0 as ::core::ffi::c_int;
    }
    minimum = minimum.wrapping_sub((*wp).base_offset);
    if minimum != 0 as size_t {
        log_debug(
            b"%s: %%%u has %zu minimum (of %zu) bytes used\0".as_ptr()
                as *const ::core::ffi::c_char,
            b"server_client_check_pane_buffer\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp).id.get(),
            minimum,
            window_pane_input_len(wp),
        );
        window_pane_drain_input(wp, minimum);
        if (*wp).base_offset > (SIZE_MAX as size_t).wrapping_sub(minimum) {
            log_debug(
                b"%s: %%%u base offset has wrapped\0".as_ptr() as *const ::core::ffi::c_char,
                b"server_client_check_pane_buffer\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp).id.get(),
            );
            (*wp).offset.used = (*wp).offset.used.wrapping_sub((*wp).base_offset);
            if (*wp).pipe_fd != -1 as ::core::ffi::c_int {
                (*wp).pipe_offset.used = (*wp).pipe_offset.used.wrapping_sub((*wp).base_offset);
            }
            c = server_clients.tqh_first;
            while !c.is_null() {
                if !((*c).session.is_null() || !(*c).flags & CLIENT_CONTROL as uint64_t != 0) {
                    wpo = control_pane_offset(c, wp, &raw mut flag);
                    if !wpo.is_null() && flag == 0 {
                        (*wpo).used = (*wpo).used.wrapping_sub((*wp).base_offset);
                    }
                }
                c = (*c).entry.tqe_next;
            }
            (*wp).base_offset = minimum;
        } else {
            (*wp).base_offset = (*wp).base_offset.wrapping_add(minimum);
        }
    }
    log_debug(
        b"%s: pane %%%u is %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_client_check_pane_buffer\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
        if off != 0 {
            b"off\0".as_ptr() as *const ::core::ffi::c_char
        } else {
            b"on\0".as_ptr() as *const ::core::ffi::c_char
        },
    );
    #[cfg(soma_internal_resource_probe)]
    crate::runtime::probe::observe_pane_maintenance(
        (*wp).id.get(),
        attached_clients,
        window_pane_input_len(wp),
        (*wp).pipe_fd != -1 as ::core::ffi::c_int,
        crate::mux::window::window_pane_pipe_queue(wp),
        off != 0,
    );
    if off != 0 {
        window_pane_set_read_enabled(wp, false);
    } else {
        window_pane_set_read_enabled(wp, true);
    };
}
unsafe extern "C" fn server_client_prompt_cursor(
    mut c: *mut client,
    mut wp: *mut window_pane,
    mut mode: *mut ::core::ffi::c_int,
    mut cx: *mut u_int,
    mut cy: *mut u_int,
) -> ::core::ffi::c_int {
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut px: ::core::ffi::c_int = 0;
    let mut py: ::core::ffi::c_int = 0;
    if window_pane_has_prompt(wp) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    *mode &= !MODE_CURSOR;
    tty_window_offset(tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
    if status_at_line(c) == 0 as ::core::ffi::c_int {
        py = (*wp).yoff;
    } else {
        py = ((*wp).yoff as u_int)
            .wrapping_add((*wp).sy)
            .wrapping_sub(1 as u_int) as ::core::ffi::c_int;
    }
    px = ((*wp).xoff as u_int).wrapping_add((*wp).prompt_cx) as ::core::ffi::c_int;
    if px < ox as ::core::ffi::c_int
        || px > ox.wrapping_add(sx) as ::core::ffi::c_int
        || py < oy as ::core::ffi::c_int
        || py > oy.wrapping_add(sy) as ::core::ffi::c_int
    {
        return 1 as ::core::ffi::c_int;
    }
    *cx = (px as u_int).wrapping_sub(ox);
    *cy = (py as u_int).wrapping_sub(oy);
    r = window_visible_ranges(
        wp,
        *cx as ::core::ffi::c_int,
        *cy as ::core::ffi::c_int,
        1 as u_int,
        ::core::ptr::null_mut::<visible_ranges>(),
    );
    if window_position_is_visible(r, *cx) != 0 {
        if status_at_line(c) == 0 as ::core::ffi::c_int {
            *cy = (*cy).wrapping_add(status_line_size(c));
        }
        *mode |= MODE_CURSOR;
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn server_client_reset_state(mut c: *mut client) {
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut w: *mut window = (*(*(*c).session).curw).window;
    let mut wp: *mut window_pane = (*w).active;
    let mut r#loop: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut s: *mut screen = ::core::ptr::null_mut::<screen>();
    let mut oo: *mut options = (*(*c).session).options;
    let mut mode: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut cursor: ::core::ffi::c_int = 0;
    let mut flags: ::core::ffi::c_int = 0;
    let mut pane_mode: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut cx: u_int = 0 as u_int;
    let mut cy: u_int = 0 as u_int;
    let mut ox: u_int = 0;
    let mut oy: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut prompt: u_int = 0 as u_int;
    let mut sb_w: u_int = 0;
    let mut r: *mut visible_ranges = ::core::ptr::null_mut::<visible_ranges>();
    if (*c).flags & (CLIENT_CONTROL | CLIENT_SUSPENDED) as uint64_t != 0 {
        return;
    }
    flags = (*tty).flags & TTY_BLOCK;
    (*tty).flags &= !TTY_BLOCK;
    if (*c).overlay_draw.is_some() {
        if (*c).overlay_mode.is_some() {
            s = (*c).overlay_mode.expect("non-null function pointer")(
                c,
                (*c).overlay_data,
                &raw mut cx,
                &raw mut cy,
            );
        }
    } else if !(*w).menu.is_null() {
        menu_get_cursor((*w).menu, &raw mut cx, &raw mut cy);
        s = menu_screen((*w).menu);
    } else if !wp.is_null() && (*c).prompt.is_null() {
        s = (*wp).screen;
    } else {
        s = (*c).status.active;
    }
    if !s.is_null() {
        mode = (*s).mode;
    }
    if log_get_level() != 0 as ::core::ffi::c_int {
        log_debug(
            b"%s: client %s mode %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"server_client_reset_state\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            screen_mode_to_string(mode),
        );
    }
    tty_region_off(tty);
    tty_margin_off(tty);
    if !(*c).prompt.is_null() {
        prompt = 1 as u_int;
        status_prompt_cursor(c, &raw mut cx, &raw mut cy);
    } else if !wp.is_null() && (*c).overlay_draw.is_none() {
        if !(*w).menu.is_null() {
            tty_window_offset(tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
            if cx < ox || cx >= ox.wrapping_add(sx) || cy < oy || cy >= oy.wrapping_add(sy) {
                mode &= !MODE_CURSOR;
            } else {
                cx = cx.wrapping_sub(ox);
                cy = cy.wrapping_sub(oy);
                if status_at_line(c) == 0 as ::core::ffi::c_int {
                    cy = cy.wrapping_add(status_line_size(c));
                }
            }
            prompt = 1 as u_int;
        } else {
            prompt = server_client_prompt_cursor(c, wp, &raw mut mode, &raw mut cx, &raw mut cy)
                as u_int;
        }
        if prompt == 0 {
            cursor = 0 as ::core::ffi::c_int;
            pane_mode = (*wp).base.mode;
            tty_window_offset(tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
            if (*wp).xoff + (*s).cx as ::core::ffi::c_int >= ox as ::core::ffi::c_int
                && (*wp).xoff + (*s).cx as ::core::ffi::c_int
                    <= ox as ::core::ffi::c_int + sx as ::core::ffi::c_int
                && (*wp).yoff + (*s).cy as ::core::ffi::c_int >= oy as ::core::ffi::c_int
                && (*wp).yoff + (*s).cy as ::core::ffi::c_int
                    <= oy as ::core::ffi::c_int + sy as ::core::ffi::c_int
            {
                cursor = 1 as ::core::ffi::c_int;
                cx = ((*wp).xoff + (*s).cx as ::core::ffi::c_int - ox as ::core::ffi::c_int)
                    as u_int;
                cy = ((*wp).yoff + (*s).cy as ::core::ffi::c_int - oy as ::core::ffi::c_int)
                    as u_int;
                r = window_visible_ranges(
                    wp,
                    cx as ::core::ffi::c_int,
                    cy as ::core::ffi::c_int,
                    1 as u_int,
                    ::core::ptr::null_mut::<visible_ranges>(),
                );
                if window_position_is_visible(r, cx) == 0 {
                    cursor = 0 as ::core::ffi::c_int;
                }
                if window_pane_scrollbar_overlay_visible(wp) != 0 {
                    sb_w = (*wp).scrollbar_style.width as u_int;
                    if sb_w > (*wp).sx {
                        sb_w = (*wp).sx;
                    }
                    if sb_w != 0 as u_int && (*w).sb_pos == PANE_SCROLLBARS_LEFT {
                        if (*s).cx < sb_w {
                            cursor = 0 as ::core::ffi::c_int;
                        }
                    } else if sb_w != 0 as u_int && (*s).cx >= (*wp).sx.wrapping_sub(sb_w) {
                        cursor = 0 as ::core::ffi::c_int;
                    }
                }
                if status_at_line(c) == 0 as ::core::ffi::c_int {
                    cy = cy.wrapping_add(status_line_size(c));
                }
            }
            if cursor == 0 {
                mode &= !MODE_CURSOR;
            }
        }
    } else if (*c).overlay_mode.is_none() || s.is_null() {
        mode &= !MODE_CURSOR;
    }
    if !pane_mode & MODE_SYNC != 0 {
        log_debug(
            b"%s: cursor to %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"server_client_reset_state\0".as_ptr() as *const ::core::ffi::c_char,
            cx,
            cy,
        );
        tty_cursor(tty, cx, cy);
    } else {
        mode &= !CURSOR_MODES;
        mode |= (*tty).mode & CURSOR_MODES;
        s = ::core::ptr::null_mut::<screen>();
    }
    if options_get_number(oo, b"mouse\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
        if (*c).overlay_draw.is_none() && (*w).menu.is_null() {
            mode &= !ALL_MOUSE_MODES;
            r#loop = (*w).panes.tqh_first;
            while !r#loop.is_null() {
                if (*(*r#loop).screen).mode & MODE_MOUSE_ALL != 0 {
                    mode |= MODE_MOUSE_ALL;
                }
                r#loop = (*r#loop).entry.tqe_next;
            }
        }
        if options_get_number(
            oo,
            b"focus-follows-mouse\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0
            || (*w).sb == PANE_SCROLLBARS_MODAL
            || (*w).sb == PANE_SCROLLBARS_AUTOHIDE
        {
            mode |= MODE_MOUSE_ALL;
        } else if !mode & MODE_MOUSE_ALL != 0 {
            mode |= MODE_MOUSE_BUTTON;
        }
    }
    if (*c).overlay_draw.is_none() && prompt != 0 {
        mode &= !MODE_BRACKETPASTE;
    }
    tty_update_mode(tty, mode, s);
    tty_reset(tty);
    tty_sync_end(tty);
    (*tty).flags |= flags;
}
unsafe fn server_client_repeat_deadline(mut c: *mut client) {
    if (*c).flags & CLIENT_REPEAT as uint64_t != 0 {
        server_client_set_key_table(c, ::core::ptr::null::<::core::ffi::c_char>());
        (*c).flags &= !CLIENT_REPEAT as uint64_t;
        server_status_client(c);
    }
}
unsafe fn server_client_click_deadline(mut c: *mut client) {
    let mut event: *mut key_event = ::core::ptr::null_mut::<key_event>();
    log_debug(b"click timer expired\0".as_ptr() as *const ::core::ffi::c_char);
    if (*c).flags & CLIENT_TRIPLECLICK as uint64_t != 0 {
        event = xcalloc(1 as size_t, ::core::mem::size_of::<key_event>()) as *mut key_event;
        (*event).key = key_code_special::KEYC_DOUBLECLICK.0 as key_code;
        memcpy(
            &raw mut (*event).m as *mut ::core::ffi::c_void,
            &raw mut (*c).click_event as *const ::core::ffi::c_void,
            ::core::mem::size_of::<mouse_event>(),
        );
        if server_client_handle_key(c, event) == 0 {
            free((*event).buf as *mut ::core::ffi::c_void);
            free(event as *mut ::core::ffi::c_void);
        }
    }
    (*c).flags &= !(CLIENT_DOUBLECLICK | CLIENT_TRIPLECLICK) as uint64_t;
}
unsafe extern "C" fn server_client_start_exit_timer(mut c: *mut client) {
    let (core, key) = server_client_core(c);
    let owner = DeadlineOwner::Client(key);
    if !core.is_armed(owner, DeadlineKind::ClientExit) {
        core.try_arm(
            owner,
            DeadlineKind::ClientExit,
            (*c).exit_deadline_order
                .expect("client missing exit deadline order"),
            Instant::now() + Duration::from_secs(10),
        )
        .unwrap_or_else(|_| {
            fatal(
                b"client exit deadline registration failed\0"
                    .as_ptr()
                    .cast(),
            )
        });
    }
}
unsafe fn server_client_exit_deadline(mut c: *mut client) {
    if (*c).flags & (CLIENT_DEAD | CLIENT_SUSPENDED) as uint64_t != 0 {
        return;
    }
    if (*c).flags & CLIENT_EXITED as uint64_t != 0 {
        log_debug(
            b"%s: %s took too long to exit\0".as_ptr() as *const ::core::ffi::c_char,
            b"server_client_exit_timer\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        server_client_lost(c);
    } else if (*c).flags & CLIENT_EXIT as uint64_t != 0 {
        log_debug(
            b"%s: %s took too long to flush\0".as_ptr() as *const ::core::ffi::c_char,
            b"server_client_exit_timer\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        server_client_check_exit(c, 1 as ::core::ffi::c_int);
    }
}

pub(crate) unsafe fn server_client_handle_deadline(c: *mut client, due: DueDeadline) {
    let (_, key) = server_client_core(c);
    assert_eq!(
        due.owner,
        DeadlineOwner::Client(key),
        "client deadline owner changed"
    );
    match due.kind {
        DeadlineKind::ClientOverlay => server_client_clear_overlay(c),
        DeadlineKind::ClientKeyRepeat => server_client_repeat_deadline(c),
        DeadlineKind::ClientClick => server_client_click_deadline(c),
        DeadlineKind::ClientExit => server_client_exit_deadline(c),
        _ => panic!("unexpected client deadline kind: {:?}", due.kind),
    }
}

unsafe extern "C" fn server_client_check_exit(mut c: *mut client, mut force: ::core::ffi::c_int) {
    let mut name: *const ::core::ffi::c_char = (*c).exit_session;
    let mut data: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut size: size_t = 0;
    let mut msize: size_t = 0;
    if (*c).flags & (CLIENT_DEAD | CLIENT_EXITED) as uint64_t != 0 {
        return;
    }
    if !(*c).flags & CLIENT_EXIT as uint64_t != 0 {
        return;
    }
    if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        if force != 0 {
            control_discard_all(c);
        } else {
            control_discard(c);
            if control_all_done(c) == 0 {
                server_client_start_exit_timer(c);
                return;
            }
        }
    }
    if force == 0 {
        let (core, key) = server_client_core(c);
        for file in file_keys(core, FileScope::Client(key)) {
            if file_pending_bytes(core, file) != 0 {
                server_client_start_exit_timer(c);
                return;
            }
        }
    }
    (*c).flags |= CLIENT_EXITED as uint64_t;
    let (core, key) = server_client_core(c);
    core.disarm(DeadlineOwner::Client(key), DeadlineKind::ClientExit);
    server_client_start_exit_timer(c);
    match (*c).exit_type {
        C2Rust_Unnamed_34::CLIENT_EXIT_RETURN => {
            if !(*c).exit_message.is_null() {
                msize = strlen((*c).exit_message).wrapping_add(1 as size_t);
            } else {
                msize = 0 as size_t;
            }
            size = ::core::mem::size_of::<::core::ffi::c_int>().wrapping_add(msize) as size_t;
            data = xmalloc(size) as *mut ::core::ffi::c_char;
            memcpy(
                data as *mut ::core::ffi::c_void,
                &raw mut (*c).retval as *const ::core::ffi::c_void,
                ::core::mem::size_of::<::core::ffi::c_int>(),
            );
            if !(*c).exit_message.is_null() {
                memcpy(
                    data.offset(::core::mem::size_of::<::core::ffi::c_int>() as isize)
                        as *mut ::core::ffi::c_void,
                    (*c).exit_message as *const ::core::ffi::c_void,
                    msize,
                );
            }
            proc_send(
                (*c).peer,
                msgtype::MSG_EXIT,
                -1 as ::core::ffi::c_int,
                data as *const ::core::ffi::c_void,
                size,
            );
            free(data as *mut ::core::ffi::c_void);
        }
        C2Rust_Unnamed_34::CLIENT_EXIT_SHUTDOWN => {
            proc_send(
                (*c).peer,
                msgtype::MSG_SHUTDOWN,
                -1 as ::core::ffi::c_int,
                ::core::ptr::null::<::core::ffi::c_void>(),
                0 as size_t,
            );
        }
        C2Rust_Unnamed_34::CLIENT_EXIT_DETACH => {
            proc_send(
                (*c).peer,
                (*c).exit_msgtype,
                -1 as ::core::ffi::c_int,
                name as *const ::core::ffi::c_void,
                strlen(name).wrapping_add(1 as size_t),
            );
        }
        _ => {}
    };
}
unsafe fn server_client_handle_redraw_due(due: DueDeadline) {
    if due.owner != DeadlineOwner::Role || due.kind != DeadlineKind::Redraw {
        return;
    }
    log_debug(b"redraw timer fired\0".as_ptr() as *const ::core::ffi::c_char);
}
unsafe extern "C" fn server_client_check_modes(mut c: *mut client) {
    let mut w: *mut window = (*(*(*c).session).curw).window;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    if (*c).flags & (CLIENT_CONTROL | CLIENT_SUSPENDED) as uint64_t != 0 {
        return;
    }
    if !(*c).flags & CLIENT_REDRAWSTATUS as uint64_t != 0 {
        return;
    }
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        wme = (*wp).modes.tqh_first;
        if !wme.is_null() && (*(*wme).mode).update.is_some() {
            (*(*wme).mode).update.expect("non-null function pointer")(wme);
        }
        wp = (*wp).entry.tqe_next;
    }
}
unsafe extern "C" fn server_client_any_pane_redraw(mut c: *mut client) -> ::core::ffi::c_int {
    let mut s: *mut session = (*c).session;
    let mut w: *mut window = (*(*s).curw).window;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if (*c).flags & CLIENT_REDRAWWINDOW as uint64_t != 0 {
        return 1 as ::core::ffi::c_int;
    }
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if (*wp).flags & (PANE_REDRAW | PANE_REDRAWSCROLLBAR) != 0 {
            return 1 as ::core::ffi::c_int;
        }
        wp = (*wp).entry.tqe_next;
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn server_client_check_redraw(mut c: *mut client) {
    let mut s: *mut session = (*c).session;
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut w: *mut window = (*(*s).curw).window;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut needed: ::core::ffi::c_int = 0;
    let mut tflags: ::core::ffi::c_int = 0;
    let mut mode: ::core::ffi::c_int = (*tty).mode;
    let mut n: size_t = 0;
    if (*c).flags & (CLIENT_CONTROL | CLIENT_SUSPENDED) as uint64_t != 0 {
        return;
    }
    if (*c).flags & CLIENT_ALLREDRAWFLAGS as uint64_t != 0 {
        log_debug(
            b"%s: redraw%s%s%s%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            if (*c).flags & CLIENT_REDRAWWINDOW as uint64_t != 0 {
                b" window\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
            if (*c).flags & CLIENT_REDRAWSTATUS as uint64_t != 0 {
                b" status\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
            if (*c).flags & CLIENT_REDRAWBORDERS as uint64_t != 0 {
                b" borders\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
            if (*c).flags & CLIENT_REDRAWOVERLAY as uint64_t != 0 {
                b" overlay\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
            if (*c).flags & CLIENT_REDRAWMENU as uint64_t != 0 {
                b" menu\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
        );
    }
    needed = 0 as ::core::ffi::c_int;
    if (*c).flags as ::core::ffi::c_ulonglong
        & (CLIENT_ALLREDRAWFLAGS as ::core::ffi::c_ulonglong | CLIENT_REDRAWSCROLLBARS)
        != 0
    {
        needed = 1 as ::core::ffi::c_int;
    } else if server_client_any_pane_redraw(c) != 0 {
        needed = 1 as ::core::ffi::c_int;
    }
    if needed == 0 {
        (*c).flags &= !CLIENT_STATUSFORCE as uint64_t;
        return;
    }
    n = tty_output_len(tty);
    if n != 0 as size_t || (*tty).flags & TTY_BLOCK != 0 {
        if n != 0 as size_t {
            log_debug(
                b"%s: redraw deferred (%zu left)\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
                n,
            );
        } else {
            log_debug(
                b"%s: redraw deferred (blocked)\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
            );
        }
        let (core, _) = server_client_core(c);
        let owner = DeadlineOwner::Role;
        if !core.is_armed(owner, DeadlineKind::Redraw) {
            log_debug(b"redraw timer started\0".as_ptr() as *const ::core::ffi::c_char);
            let order = core
                .role_deadline_order(DeadlineKind::Redraw)
                .unwrap_or_else(|_| fatal(b"out of memory\0".as_ptr().cast()));
            core.try_arm(
                owner,
                DeadlineKind::Redraw,
                order,
                Instant::now() + Duration::from_millis(1),
            )
            .unwrap_or_else(|_| fatal(b"out of memory\0".as_ptr().cast()));
        }
        wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            if (*wp).flags & PANE_REDRAW != 0 {
                (*c).flags |= CLIENT_REDRAWWINDOW as uint64_t;
                break;
            } else {
                if (*wp).flags & PANE_REDRAWSCROLLBAR != 0 {
                    (*c).flags = ((*c).flags as ::core::ffi::c_ulonglong | CLIENT_REDRAWSCROLLBARS)
                        as uint64_t;
                }
                wp = (*wp).entry.tqe_next;
            }
        }
        return;
    }
    log_debug(
        b"%s: redraw needed\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
    );
    tflags = (*tty).flags & (TTY_BLOCK | TTY_FREEZE | TTY_NOCURSOR);
    (*tty).flags = (*tty).flags & !(TTY_BLOCK | TTY_FREEZE) | TTY_NOCURSOR;
    if !(*c).flags & CLIENT_REDRAWWINDOW as uint64_t != 0 {
        wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            if (*wp).flags & PANE_REDRAW != 0 {
                log_debug(
                    b"%s: redraw pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
                    b"server_client_check_redraw\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id.get(),
                );
                redraw_pane(c, wp);
            } else if (*wp).flags & PANE_REDRAWSCROLLBAR != 0
                || (*c).flags as ::core::ffi::c_ulonglong & CLIENT_REDRAWSCROLLBARS != 0
            {
                log_debug(
                    b"%s: redraw scrollbar %%%u\0".as_ptr() as *const ::core::ffi::c_char,
                    b"server_client_check_redraw\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp).id.get(),
                );
                redraw_pane_scrollbar(c, wp);
            }
            wp = (*wp).entry.tqe_next;
        }
    }
    if (*c).flags & CLIENT_ALLREDRAWFLAGS as uint64_t != 0 {
        if options_get_number(
            (*s).options,
            b"set-titles\0".as_ptr() as *const ::core::ffi::c_char,
        ) != 0
        {
            server_client_set_title(c);
            server_client_set_path(c);
        }
        server_client_set_progress_bar(c);
        redraw_screen(c);
    }
    (*tty).flags = (*tty).flags & !TTY_NOCURSOR | tflags & TTY_NOCURSOR;
    tty_update_mode(tty, mode, ::core::ptr::null_mut::<screen>());
    (*tty).flags = (*tty).flags & !(TTY_BLOCK | TTY_FREEZE | TTY_NOCURSOR) | tflags;
    (*c).flags = ((*c).flags as ::core::ffi::c_ulonglong
        & !(CLIENT_ALLREDRAWFLAGS as ::core::ffi::c_ulonglong
            | CLIENT_REDRAWSCROLLBARS
            | CLIENT_STATUSFORCE as ::core::ffi::c_ulonglong)) as uint64_t;
    (*c).redraw = tty_output_len(tty);
    log_debug(
        b"%s: redraw added %zu bytes\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*c).redraw,
    );
}
unsafe extern "C" fn server_client_set_title(mut c: *mut client) {
    let mut s: *mut session = (*c).session;
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut title: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    template = options_get_string(
        (*s).options,
        b"set-titles-string\0".as_ptr() as *const ::core::ffi::c_char,
    );
    let (core, _) = server_client_core(c);
    ft = format_create(
        core,
        c,
        ::core::ptr::null_mut::<cmdq_item>(),
        FORMAT_NONE,
        0 as ::core::ffi::c_int,
    );
    format_defaults(
        ft,
        c,
        ::core::ptr::null_mut::<session>(),
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
    title = format_expand_time(ft, template);
    if (*c).title.is_null() || strcmp(title, (*c).title) != 0 as ::core::ffi::c_int {
        free((*c).title as *mut ::core::ffi::c_void);
        (*c).title = xstrdup(title);
        tty_set_title(&raw mut (*c).tty, (*c).title);
    }
    free(title as *mut ::core::ffi::c_void);
    format_free(ft);
}
unsafe extern "C" fn server_client_set_path(mut c: *mut client) {
    let mut s: *mut session = (*c).session;
    let mut path: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if (*s).curw.is_null() || (*(*(*s).curw).window).active.is_null() {
        return;
    }
    if (*(*(*(*s).curw).window).active).base.path.is_null() {
        path = b"\0".as_ptr() as *const ::core::ffi::c_char;
    } else {
        path = (*(*(*(*s).curw).window).active).base.path;
    }
    if (*c).path.is_null() || strcmp(path, (*c).path) != 0 as ::core::ffi::c_int {
        free((*c).path as *mut ::core::ffi::c_void);
        (*c).path = xstrdup(path);
        tty_set_path(&raw mut (*c).tty, (*c).path);
    }
}
unsafe extern "C" fn server_client_set_progress_bar(mut c: *mut client) {
    let mut s: *mut session = (*c).session;
    let mut pane_pb: *mut progress_bar = ::core::ptr::null_mut::<progress_bar>();
    if (*s).curw.is_null() || (*(*(*s).curw).window).active.is_null() {
        return;
    }
    pane_pb = &raw mut (*(*(*(*s).curw).window).active).base.progress_bar;
    if (*pane_pb).state.0 == (*c).progress_bar.state.0
        && (*pane_pb).progress == (*c).progress_bar.progress
    {
        return;
    }
    memcpy(
        &raw mut (*c).progress_bar as *mut ::core::ffi::c_void,
        pane_pb as *const ::core::ffi::c_void,
        ::core::mem::size_of::<progress_bar>(),
    );
    tty_set_progress_bar(&raw mut (*c).tty, &raw mut (*c).progress_bar);
}
unsafe fn server_client_dispatch(
    mut imsg: *mut imsg,
    mut arg: *mut ::core::ffi::c_void,
    driver: &mut crate::app::driver::RoleDriver,
) {
    let mut c: *mut client = arg as *mut client;
    let mut datalen: ssize_t = 0;
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut old_sx: u_int = 0;
    let mut old_sy: u_int = 0;
    if (*c).flags & CLIENT_DEAD as uint64_t != 0 {
        return;
    }
    if imsg.is_null() {
        server_client_lost(c);
        return;
    }
    let (core, key) = server_client_core(c);
    let file_scope = FileScope::Client(key);
    datalen = ((*imsg).hdr.len as usize).wrapping_sub(IMSG_HEADER_SIZE) as ssize_t;
    '_bad: {
        match (*imsg).hdr.r#type {
            107 | 108 | 105 | 109 | 100 | 111 | 104 | 110 | 101 | 112 | 102 | 106 => {
                if server_client_dispatch_identify(c, imsg, driver) != 0 as ::core::ffi::c_int {
                    break '_bad;
                }
            }
            200 => {
                if server_client_dispatch_command(c, imsg) != 0 as ::core::ffi::c_int {
                    break '_bad;
                }
            }
            208 => {
                if datalen != 0 as ssize_t {
                    break '_bad;
                } else if (*c).flags & CLIENT_CONTROL as uint64_t == 0 {
                    server_client_update_latest(c);
                    old_sx = (*c).tty.sx;
                    old_sy = (*c).tty.sy;
                    tty_resize(&raw mut (*c).tty);
                    tty_repeat_requests(&raw mut (*c).tty, 0 as ::core::ffi::c_int);
                    recalculate_sizes();
                    if (*c).overlay_resize.is_none() {
                        server_client_clear_overlay(c);
                    } else {
                        (*c).overlay_resize.expect("non-null function pointer")(
                            c,
                            (*c).overlay_data,
                        );
                    }
                    server_redraw_client(c);
                    if !(*c).session.is_null() {
                        server_client_fire_resized(c, old_sx, old_sy);
                    }
                }
            }
            205 => {
                if datalen != 0 as ssize_t {
                    break '_bad;
                } else {
                    server_client_set_session(c, ::core::ptr::null_mut::<session>());
                    recalculate_sizes();
                    if (*c).flags & CLIENT_TERMINAL as uint64_t != 0 {
                        tty_close(&raw mut (*c).tty);
                    } else {
                        proc_send((*c).peer, msgtype::MSG_EXITED, -1, ::core::ptr::null(), 0);
                    }
                }
            }
            216 | 215 => {
                if datalen != 0 as ssize_t {
                    break '_bad;
                } else if (*c).flags & CLIENT_SUSPENDED as uint64_t != 0 {
                    (*c).flags &= !CLIENT_SUSPENDED as uint64_t;
                    if !((*c).fd == -1 as ::core::ffi::c_int || (*c).session.is_null()) {
                        s = (*c).session;
                        if gettimeofday(&raw mut (*c).activity_time, NULL)
                            != 0 as ::core::ffi::c_int
                        {
                            fatal(b"gettimeofday failed\0".as_ptr() as *const ::core::ffi::c_char);
                        }
                        tty_start_tty(&raw mut (*c).tty);
                        server_redraw_client(c);
                        recalculate_sizes();
                        if !s.is_null() {
                            session_update_activity(s, &raw mut (*c).activity_time);
                        }
                    }
                }
            }
            209 => {
                if datalen != 0 as ssize_t {
                    break '_bad;
                } else if server_client_dispatch_shell(c) != 0 as ::core::ffi::c_int {
                    break '_bad;
                }
            }
            305 => {
                if file_write_ready(core, file_scope, imsg) != 0 as ::core::ffi::c_int {
                    break '_bad;
                }
            }
            308 => {
                if file_write_done(core, file_scope, imsg) != 0 as ::core::ffi::c_int {
                    break '_bad;
                }
            }
            301 => {
                if file_read_data(core, file_scope, imsg) != 0 as ::core::ffi::c_int {
                    break '_bad;
                }
            }
            302 => {
                if file_read_done(core, file_scope, imsg) != 0 as ::core::ffi::c_int {
                    break '_bad;
                }
            }
            _ => {}
        }
        return;
    }
    log_debug(
        b"client %p invalid message type %d\0".as_ptr() as *const ::core::ffi::c_char,
        c,
        (*imsg).hdr.r#type,
    );
    proc_kill_peer((*c).peer);
}
unsafe extern "C" fn server_client_read_only(
    mut item: *mut cmdq_item,
    _data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    cmdq_error_fmt(item, |message| message.bytes(b"client is read-only"));
    return cmd_retval::CMD_RETURN_ERROR;
}
unsafe extern "C" fn server_client_default_command(
    mut item: *mut cmdq_item,
    _data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut c: *mut client = cmdq_get_client(item);
    let mut cmdlist: *mut cmd_list = ::core::ptr::null_mut::<cmd_list>();
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    cmdlist = options_get_command(
        global_options,
        b"default-client-command\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if (*c).flags & CLIENT_READONLY as uint64_t != 0
        && cmd_list_all_have(cmdlist, CMD_READONLY) == 0
    {
        new_item = cmdq_get_callback1(
            b"server_client_read_only\0".as_ptr() as *const ::core::ffi::c_char,
            Some(
                server_client_read_only
                    as unsafe extern "C" fn(
                        *mut cmdq_item,
                        *mut ::core::ffi::c_void,
                        &mut crate::app::driver::IoContext<'_>,
                    ) -> cmd_retval,
            ),
            ::core::ptr::null_mut::<::core::ffi::c_void>(),
        );
    } else {
        new_item = cmdq_get_command(cmdlist, ::core::ptr::null_mut::<cmdq_state>());
    }
    cmdq_insert_after(item, new_item);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn server_client_command_done(
    mut item: *mut cmdq_item,
    _data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut c: *mut client = cmdq_get_client(item);
    if !(*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
        (*c).flags |= CLIENT_EXIT as uint64_t;
    } else if !(*c).flags & CLIENT_EXIT as uint64_t != 0 {
        if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
            control_ready(c);
        }
        tty_send_requests(&raw mut (*c).tty);
    }
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe extern "C" fn server_client_dispatch_command(
    mut c: *mut client,
    mut imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let mut data: msg_command = msg_command { argc: 0 };
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut len: size_t = 0;
    let mut argc: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut argv: *mut *mut ::core::ffi::c_char =
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut pr: *mut cmd_parse_result = ::core::ptr::null_mut::<cmd_parse_result>();
    let mut values: *mut args_value = ::core::ptr::null_mut::<args_value>();
    let mut new_item: *mut cmdq_item = ::core::ptr::null_mut::<cmdq_item>();
    if (*c).flags & CLIENT_EXIT as uint64_t != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if ((*imsg).hdr.len as usize).wrapping_sub(IMSG_HEADER_SIZE)
        < ::core::mem::size_of::<msg_command>()
    {
        return -1 as ::core::ffi::c_int;
    }
    memcpy(
        &raw mut data as *mut ::core::ffi::c_void,
        (*imsg).data,
        ::core::mem::size_of::<msg_command>(),
    );
    buf = ((*imsg).data as *mut ::core::ffi::c_char)
        .offset(::core::mem::size_of::<msg_command>() as isize);
    len = ((*imsg).hdr.len as usize)
        .wrapping_sub(IMSG_HEADER_SIZE)
        .wrapping_sub(::core::mem::size_of::<msg_command>()) as size_t;
    if len > 0 as size_t
        && *buf.offset(len.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
            != '\0' as ::core::ffi::c_int
    {
        return -1 as ::core::ffi::c_int;
    }
    '_error: {
        if cmd_unpack_argv(buf, len, data.argc, &raw mut argv) != 0 as ::core::ffi::c_int {
            cause = xstrdup(b"command too long\0".as_ptr() as *const ::core::ffi::c_char);
        } else {
            argc = data.argc;
            if argc == 0 as ::core::ffi::c_int {
                new_item = cmdq_get_callback1(
                    b"server_client_default_command\0".as_ptr() as *const ::core::ffi::c_char,
                    Some(
                        server_client_default_command
                            as unsafe extern "C" fn(
                                *mut cmdq_item,
                                *mut ::core::ffi::c_void,
                                &mut crate::app::driver::IoContext<'_>,
                            ) -> cmd_retval,
                    ),
                    ::core::ptr::null_mut::<::core::ffi::c_void>(),
                );
            } else {
                values = args_from_vector(argc, argv);
                pr = cmd_parse_from_arguments(
                    values,
                    argc as u_int,
                    ::core::ptr::null_mut::<cmd_parse_input>(),
                );
                match (*pr).status {
                    cmd_parse_status::CMD_PARSE_ERROR => {
                        cause = (*pr).error;
                        break '_error;
                    }
                    cmd_parse_status::CMD_PARSE_SUCCESS | _ => {
                        args_free_values(values, argc as u_int);
                        free(values as *mut ::core::ffi::c_void);
                        cmd_free_argv(argc, argv);
                        if (*c).flags & CLIENT_READONLY as uint64_t != 0
                            && cmd_list_all_have((*pr).cmdlist, CMD_READONLY) == 0
                        {
                            new_item = cmdq_get_callback1(
                                b"server_client_read_only\0".as_ptr() as *const ::core::ffi::c_char,
                                Some(
                                    server_client_read_only
                                        as unsafe extern "C" fn(
                                            *mut cmdq_item,
                                            *mut ::core::ffi::c_void,
                                            &mut crate::app::driver::IoContext<'_>,
                                        )
                                            -> cmd_retval,
                                ),
                                ::core::ptr::null_mut::<::core::ffi::c_void>(),
                            );
                        } else {
                            new_item = cmdq_get_command(
                                (*pr).cmdlist,
                                ::core::ptr::null_mut::<cmdq_state>(),
                            );
                        }
                        cmd_list_free((*pr).cmdlist);
                    }
                }
            }
            cmdq_append(c, new_item);
            cmdq_append(
                c,
                cmdq_get_callback1(
                    b"server_client_command_done\0".as_ptr() as *const ::core::ffi::c_char,
                    Some(
                        server_client_command_done
                            as unsafe extern "C" fn(
                                *mut cmdq_item,
                                *mut ::core::ffi::c_void,
                                &mut crate::app::driver::IoContext<'_>,
                            ) -> cmd_retval,
                    ),
                    ::core::ptr::null_mut::<::core::ffi::c_void>(),
                ),
            );
            return 0 as ::core::ffi::c_int;
        }
    }
    cmd_free_argv(argc, argv);
    cmdq_append(c, cmdq_get_error(cause));
    free(cause as *mut ::core::ffi::c_void);
    (*c).flags |= CLIENT_EXIT as uint64_t;
    return 0 as ::core::ffi::c_int;
}
/// Take the descriptor an identification message carried, into the slot that
/// owns it until identification finishes.
///
/// Upstream lets the last message win, and a repeated or descriptor-less
/// message stays accepted here for the same reason: rejecting it would turn a
/// malformed client into a protocol error upstream does not raise. What is not
/// kept is what upstream leaks -- the descriptor being replaced is this
/// client's, and once the slot no longer names it nothing else could close it.
///
/// Returns the raw number for the log line, which is upstream's own
/// diagnostic and may be -1 when no descriptor came with the message.
unsafe fn server_client_receive_descriptor(
    slot: &mut Option<Descriptor<OwnedFd>>,
    imsg: *mut imsg,
) -> ::core::ffi::c_int {
    let fd = imsg_get_fd(imsg);
    *slot = if fd < 0 {
        None
    } else {
        Some(Descriptor::owned(OwnedFd::from_raw_fd(fd)))
    };
    fd
}

unsafe extern "C" fn server_client_dispatch_identify(
    mut c: *mut client,
    mut imsg: *mut imsg,
    driver: &mut crate::app::driver::RoleDriver,
) -> ::core::ffi::c_int {
    let mut data: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut home: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut datalen: size_t = 0;
    let mut flags: ::core::ffi::c_int = 0;
    let mut feat: ::core::ffi::c_int = 0;
    let mut longflags: uint64_t = 0;
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if (*c).flags & CLIENT_IDENTIFIED as uint64_t != 0 {
        return -1 as ::core::ffi::c_int;
    }
    data = (*imsg).data as *const ::core::ffi::c_char;
    datalen = ((*imsg).hdr.len as usize).wrapping_sub(IMSG_HEADER_SIZE) as size_t;
    match (*imsg).hdr.r#type {
        109 => {
            if datalen != ::core::mem::size_of::<::core::ffi::c_int>() {
                return -1 as ::core::ffi::c_int;
            }
            memcpy(
                &raw mut feat as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                ::core::mem::size_of::<::core::ffi::c_int>(),
            );
            (*c).term_features |= feat;
            log_debug(
                b"client %p IDENTIFY_FEATURES %s\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                tty_get_features(feat),
            );
        }
        100 => {
            if datalen != ::core::mem::size_of::<::core::ffi::c_int>() {
                return -1 as ::core::ffi::c_int;
            }
            memcpy(
                &raw mut flags as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                ::core::mem::size_of::<::core::ffi::c_int>(),
            );
            (*c).flags |= flags as uint64_t;
            log_debug(
                b"client %p IDENTIFY_FLAGS %#x\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                flags,
            );
        }
        111 => {
            if datalen != ::core::mem::size_of::<uint64_t>() {
                return -1 as ::core::ffi::c_int;
            }
            memcpy(
                &raw mut longflags as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                ::core::mem::size_of::<uint64_t>(),
            );
            (*c).flags |= longflags;
            log_debug(
                b"client %p IDENTIFY_LONGFLAGS %#llx\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                longflags as ::core::ffi::c_ulonglong,
            );
        }
        101 => {
            if datalen == 0 as size_t
                || *data.offset(datalen.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
            {
                return -1 as ::core::ffi::c_int;
            }
            (*c).term_name = xstrdup(data);
            log_debug(
                b"client %p IDENTIFY_TERM %s\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                data,
            );
        }
        112 => {
            if datalen == 0 as size_t
                || *data.offset(datalen.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
            {
                return -1 as ::core::ffi::c_int;
            }
            (*c).term_caps = xreallocarray(
                (*c).term_caps as *mut ::core::ffi::c_void,
                (*c).term_ncaps.wrapping_add(1 as u_int) as size_t,
                ::core::mem::size_of::<*mut ::core::ffi::c_char>(),
            ) as *mut *mut ::core::ffi::c_char;
            let c2rust_fresh0 = (*c).term_ncaps;
            (*c).term_ncaps = (*c).term_ncaps.wrapping_add(1);
            *(*c).term_caps.offset(c2rust_fresh0 as isize) = xstrdup(data);
            log_debug(
                b"client %p IDENTIFY_TERMINFO %s\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                data,
            );
        }
        102 => {
            if datalen == 0 as size_t
                || *data.offset(datalen.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
            {
                return -1 as ::core::ffi::c_int;
            }
            (*c).ttyname = xstrdup(data);
            log_debug(
                b"client %p IDENTIFY_TTYNAME %s\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                data,
            );
        }
        108 => {
            if datalen == 0 as size_t
                || *data.offset(datalen.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
            {
                return -1 as ::core::ffi::c_int;
            }
            if access(data, X_OK) == 0 as ::core::ffi::c_int {
                (*c).cwd = xstrdup(data);
            } else {
                home = find_home();
                if !home.is_null() {
                    (*c).cwd = xstrdup(home);
                } else {
                    (*c).cwd = xstrdup(b"/\0".as_ptr() as *const ::core::ffi::c_char);
                }
            }
            log_debug(
                b"client %p IDENTIFY_CWD %s\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                data,
            );
        }
        104 => {
            if datalen != 0 as size_t {
                return -1 as ::core::ffi::c_int;
            }
            let fd = server_client_receive_descriptor(&mut client_identified(c).stdin, imsg);
            log_debug(
                b"client %p IDENTIFY_STDIN %d\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                fd,
            );
        }
        110 => {
            if datalen != 0 as size_t {
                return -1 as ::core::ffi::c_int;
            }
            let fd = server_client_receive_descriptor(&mut client_identified(c).stdout, imsg);
            log_debug(
                b"client %p IDENTIFY_STDOUT %d\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                fd,
            );
        }
        105 => {
            if datalen == 0 as size_t
                || *data.offset(datalen.wrapping_sub(1 as size_t) as isize) as ::core::ffi::c_int
                    != '\0' as ::core::ffi::c_int
            {
                return -1 as ::core::ffi::c_int;
            }
            if !(strchr(data, '=' as ::core::ffi::c_int) as *const ::core::ffi::c_char).is_null() {
                environment::put((*c).environ, data, false);
            }
            log_debug(
                b"client %p IDENTIFY_ENVIRON %s\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                data,
            );
        }
        107 => {
            if datalen != ::core::mem::size_of::<pid_t>() {
                return -1 as ::core::ffi::c_int;
            }
            memcpy(
                &raw mut (*c).pid as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                ::core::mem::size_of::<pid_t>(),
            );
            log_debug(
                b"client %p IDENTIFY_CLIENTPID %ld\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                (*c).pid as ::core::ffi::c_long,
            );
        }
        _ => {}
    }
    if (*imsg).hdr.r#type != msgtype::MSG_IDENTIFY_DONE.0 as ::core::ffi::c_int as uint32_t {
        return 0 as ::core::ffi::c_int;
    }
    (*c).flags |= CLIENT_IDENTIFIED as uint64_t;
    if (*c).term_name.is_null()
        || *(*c).term_name as ::core::ffi::c_int == '\0' as ::core::ffi::c_int
    {
        free((*c).term_name as *mut ::core::ffi::c_void);
        (*c).term_name = xstrdup(b"unknown\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if !(*c).ttyname.is_null() && *(*c).ttyname as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        name = xstrdup((*c).ttyname);
    } else {
        xasprintf(
            &raw mut name,
            b"client-%ld\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).pid as ::core::ffi::c_long,
        );
    }
    (*c).name = name;
    log_debug(
        b"client %p name is %s\0".as_ptr() as *const ::core::ffi::c_char,
        c,
        (*c).name,
    );
    if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        control_start(c);
    } else if let Some(stdin) = client_identified(c).stdin.take() {
        let descriptor = stdin.release_ownership();
        let raw_fd = descriptor.as_raw_fd();
        let (resource, source, progress) = {
            let mut io = driver.io_context();
            let resource = match io
                .resources_mut()
                .try_register(UnregisteredResource::fd(descriptor), ModelLink::Role)
            {
                Ok(resource) => resource,
                Err(error) => {
                    drop(error.into_resource());
                    return -1;
                }
            };
            let source = io
                .resources()
                .source(resource)
                .expect("new TTY root has no epoch");
            let progress = io
                .resources()
                .transport_progress(resource)
                .expect("new TTY root has no transport progress");
            (resource, source, progress)
        };
        (*c).fd = raw_fd;
        (*(*c).tty.native).resource = Some(resource);
        (*(*c).tty.native).source = Some(source);
        (*(*c).tty.native).progress = Some(progress);
        (*(*c).tty.native).lifecycle = crate::terminal::tty::TtyNativeLifecycle::Idle;
        if tty_init(&raw mut (*c).tty, c) != 0 as ::core::ffi::c_int {
            let mut io = driver.io_context();
            let _ = io
                .resources_mut()
                .begin_quiesce(resource, crate::runtime::io::QuiesceIntent::Close);
            let _ = io.resources_mut().finish_quiesce(resource);
            (*c).fd = -1 as ::core::ffi::c_int;
        } else {
            tty_resize(&raw mut (*c).tty);
            (*c).flags |= CLIENT_TERMINAL as uint64_t;
        }
        // A terminal client writes through its TTY, so stdout is closed here
        // exactly as upstream closes it.
        client_identified(c).stdout = None;
    }
    if (*c).flags & (CLIENT_CONTROL | CLIENT_TERMINAL) as uint64_t != 0 {
        events_fire_client(
            b"client-created\0".as_ptr() as *const ::core::ffi::c_char,
            c,
        );
    }
    if (*c).flags as ::core::ffi::c_ulonglong & (CLIENT_BRACKETPASTING | CLIENT_ASSUMEPASTING) != 0
        && current_time - (*c).paste_time > CLIENT_PASTE_TIME_LIMIT as time_t
    {
        log_debug(
            b"%s: paste time limit exceeded\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        (*c).flags = ((*c).flags as ::core::ffi::c_ulonglong
            & !(CLIENT_BRACKETPASTING | CLIENT_ASSUMEPASTING)) as uint64_t;
    }
    if !(*c).flags & CLIENT_EXIT as uint64_t != 0
        && cfg_finished == 0
        && c == server_clients.tqh_first
    {
        start_cfg();
    }
    return 0 as ::core::ffi::c_int;
}
unsafe extern "C" fn server_client_dispatch_shell(mut c: *mut client) -> ::core::ffi::c_int {
    let mut shell: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    shell = options_get_string(
        global_s_options,
        b"default-shell\0".as_ptr() as *const ::core::ffi::c_char,
    );
    if checkshell(shell) == 0 {
        shell = _PATH_BSHELL.as_ptr();
    }
    proc_send(
        (*c).peer,
        msgtype::MSG_SHELL,
        -1 as ::core::ffi::c_int,
        shell as *const ::core::ffi::c_void,
        strlen(shell).wrapping_add(1 as size_t),
    );
    proc_kill_peer((*c).peer);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_get_cwd(
    mut c: *mut client,
    mut s: *mut session,
) -> *const ::core::ffi::c_char {
    let mut home: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if cfg_finished == 0 && !cfg_client.is_null() {
        return (*cfg_client).cwd;
    }
    if !c.is_null() && (*c).session.is_null() && !(*c).cwd.is_null() {
        return (*c).cwd;
    }
    if !s.is_null() && !(*s).cwd.is_null() {
        return (*s).cwd;
    }
    if !c.is_null()
        && {
            s = (*c).session;
            !s.is_null()
        }
        && !(*s).cwd.is_null()
    {
        return (*s).cwd;
    }
    home = find_home();
    if !home.is_null() {
        return home;
    }
    return b"/\0".as_ptr() as *const ::core::ffi::c_char;
}
unsafe extern "C" fn server_client_control_flags(
    mut c: *mut client,
    mut next: *const ::core::ffi::c_char,
) -> uint64_t {
    if strcmp(
        next,
        b"pause-after\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        (*c).pause_age = 0 as u_int;
        return CLIENT_CONTROL_PAUSEAFTER as uint64_t;
    }
    if sscanf(
        next,
        b"pause-after=%u\0".as_ptr() as *const ::core::ffi::c_char,
        &raw mut (*c).pause_age,
    ) == 1 as ::core::ffi::c_int
    {
        (*c).pause_age = (*c).pause_age.wrapping_mul(1000 as u_int);
        return CLIENT_CONTROL_PAUSEAFTER as uint64_t;
    }
    if strcmp(next, b"no-output\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        return CLIENT_CONTROL_NOOUTPUT as uint64_t;
    }
    if strcmp(next, b"wait-exit\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        return CLIENT_CONTROL_WAITEXIT as uint64_t;
    }
    if strcmp(
        next,
        b"new-layouts\0".as_ptr() as *const ::core::ffi::c_char,
    ) == 0 as ::core::ffi::c_int
    {
        return CLIENT_CONTROL_NEWLAYOUTS as uint64_t;
    }
    return 0 as uint64_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_set_flags(
    mut c: *mut client,
    mut flags: *const ::core::ffi::c_char,
) {
    let mut s: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut next: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut flag: uint64_t = 0;
    let mut not: ::core::ffi::c_int = 0;
    copy = xstrdup(flags);
    s = copy;
    loop {
        next = strsep(&raw mut s, b",\0".as_ptr() as *const ::core::ffi::c_char);
        if next.is_null() {
            break;
        }
        not = (*next as ::core::ffi::c_int == '!' as ::core::ffi::c_int) as ::core::ffi::c_int;
        if not != 0 {
            next = next.offset(1);
        }
        if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
            flag = server_client_control_flags(c, next);
        } else {
            flag = 0 as uint64_t;
        }
        if strcmp(next, b"read-only\0".as_ptr() as *const ::core::ffi::c_char)
            == 0 as ::core::ffi::c_int
        {
            flag = CLIENT_READONLY as uint64_t;
        } else if strcmp(
            next,
            b"ignore-size\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            flag = CLIENT_IGNORESIZE as uint64_t;
        } else if strcmp(
            next,
            b"no-detach-on-destroy\0".as_ptr() as *const ::core::ffi::c_char,
        ) == 0 as ::core::ffi::c_int
        {
            flag = CLIENT_NO_DETACH_ON_DESTROY as uint64_t;
        }
        if flag == 0 as uint64_t {
            continue;
        }
        log_debug(
            b"client %s set flag %s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            next,
        );
        if not != 0 {
            if (*c).flags & CLIENT_READONLY as uint64_t != 0 {
                flag &= !CLIENT_READONLY as uint64_t;
            }
            (*c).flags &= !flag;
        } else {
            (*c).flags |= flag;
        }
        if flag == CLIENT_CONTROL_NOOUTPUT as uint64_t {
            control_reset_offsets(c);
        }
    }
    free(copy as *mut ::core::ffi::c_void);
    proc_send(
        (*c).peer,
        msgtype::MSG_FLAGS,
        -1 as ::core::ffi::c_int,
        &raw mut (*c).flags as *const ::core::ffi::c_void,
        ::core::mem::size_of::<uint64_t>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_get_flags(mut c: *mut client) -> *const ::core::ffi::c_char {
    static mut s: [::core::ffi::c_char; 256] = [0; 256];
    let mut tmp: [::core::ffi::c_char; 32] = [0; 32];
    *(&raw mut s as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    if (*c).flags & CLIENT_ATTACHED as uint64_t != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"attached,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_FOCUSED as uint64_t != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"focused,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"control-mode,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_IGNORESIZE as uint64_t != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"ignore-size,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_NO_DETACH_ON_DESTROY != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"no-detach-on-destroy,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_CONTROL_NOOUTPUT as uint64_t != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"no-output,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_WAITEXIT != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"wait-exit,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_NEWLAYOUTS != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"new-layouts,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_PAUSEAFTER != 0 {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 32]>(),
            b"pause-after=%u,\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).pause_age.wrapping_div(1000 as u_int),
        );
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_READONLY as uint64_t != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"read-only,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_SUSPENDED as uint64_t != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"suspended,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_UTF8 as uint64_t != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"UTF-8,\0".as_ptr() as *const ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if *(&raw mut s as *mut ::core::ffi::c_char) as ::core::ffi::c_int != '\0' as ::core::ffi::c_int
    {
        s[strlen(&raw mut s as *mut ::core::ffi::c_char).wrapping_sub(1 as size_t)] =
            '\0' as ::core::ffi::c_char;
    }
    return &raw mut s as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_remove_pane(mut wp: *mut window_pane) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).tty.mouse_last_pane == (*wp).id.get() as ::core::ffi::c_int {
            (*c).tty.mouse_last_pane = -1 as ::core::ffi::c_int;
            (*c).tty.mouse_drag_update = None;
            (*c).tty.mouse_scrolling_flag = 0 as ::core::ffi::c_int;
        }
        c = (*c).entry.tqe_next;
    }
}
pub(crate) unsafe fn server_client_print(
    mut c: *mut client,
    mut parse: ::core::ffi::c_int,
    bytes: &[u8],
) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    let mut sanitized: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut escaped: *mut ::core::ffi::c_char = ::core::ptr::null_mut();
    let mut terminated = Vec::new();
    let msg: *mut ::core::ffi::c_char;
    if parse == 0 {
        utf8_stravisx(
            &raw mut escaped,
            bytes.as_ptr().cast(),
            bytes.len(),
            VIS_OCTAL | VIS_CSTYLE | VIS_NOSLASH,
        );
        msg = escaped;
    } else {
        // Everything below reads `msg` as a C string, so the message needs its
        // own terminated copy. Reserve before writing: a refused allocation has
        // to end the process the way tmux's `fatal` does, not abort on an
        // infallible append.
        terminated
            .try_reserve_exact(bytes.len() + 1)
            .unwrap_or_else(|_| fatal(b"out of memory\0".as_ptr().cast()));
        terminated.extend_from_slice(bytes);
        if terminated.last().copied() != Some(0) {
            terminated.push(0);
        }
        msg = terminated.as_mut_ptr().cast();
    }
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_client_print\0".as_ptr() as *const ::core::ffi::c_char,
        msg,
    );
    if !c.is_null() {
        if (*c).session.is_null() || (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
            if !(*c).flags & CLIENT_UTF8 as uint64_t != 0 {
                sanitized = utf8_sanitize(msg);
                if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
                    control_write_fmt(c, |line| line.c_str(sanitized));
                } else {
                    file_print_fmt(c, |message| {
                        message.c_str(sanitized);
                        message.bytes(b"\n");
                    });
                }
                free(sanitized as *mut ::core::ffi::c_void);
            } else if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
                control_write_fmt(c, |line| line.c_str(msg));
            } else {
                file_print_fmt(c, |message| {
                    message.c_str(msg);
                    message.bytes(b"\n");
                });
            }
        } else {
            wp = (*(*(*(*c).session).curw).window).active;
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
            if parse != 0 {
                let mut buffer = Buffer::new();
                let printable = if bytes.is_empty() {
                    bytes
                } else {
                    terminated.as_slice()
                };
                buffer
                    .append(printable)
                    .unwrap_or_else(|_| fatal(b"out of memory\0".as_ptr().cast()));
                loop {
                    let Some(line) = buffer
                        .take_line_bytes(crate::runtime::evbuffer_eol_style::EVBUFFER_EOL_LF)
                        .unwrap_or_else(|_| fatal(b"out of memory\0".as_ptr().cast()))
                    else {
                        break;
                    };
                    window_copy_add(wp, 1 as ::core::ffi::c_int, |added| added.bytes(&line));
                }
                let remaining = buffer.as_bytes();
                if !remaining.is_empty() {
                    window_copy_add(wp, 1 as ::core::ffi::c_int, |added| added.bytes(remaining));
                }
            } else {
                window_copy_add(wp, 0 as ::core::ffi::c_int, |added| added.c_str(msg));
            }
        }
    }
    if parse == 0 {
        free(escaped.cast());
    }
}
unsafe extern "C" fn server_client_report_theme(mut c: *mut client, mut theme: client_theme) {
    let mut old: client_theme = (*c).theme;
    if theme.0 == client_theme::THEME_LIGHT.0 {
        (*c).theme = client_theme::THEME_LIGHT;
        events_fire_client(
            b"client-light-theme\0".as_ptr() as *const ::core::ffi::c_char,
            c,
        );
    } else {
        (*c).theme = client_theme::THEME_DARK;
        events_fire_client(
            b"client-dark-theme\0".as_ptr() as *const ::core::ffi::c_char,
            c,
        );
    }
    if (*c).theme.0 != old.0 {
        server_client_update_theme_colours(c);
        if (*c).tty.flags & TTY_OPENED != 0 {
            tty_invalidate(&raw mut (*c).tty);
        }
        server_redraw_client(c);
    }
    tty_repeat_requests(&raw mut (*c).tty, 1 as ::core::ffi::c_int);
}

/// What a client owns between `MSG_IDENTIFY_STDIN`/`STDOUT` and the handover
/// at `MSG_IDENTIFY_DONE`.
///
/// Every descriptor here is one end of a real socket pair, and every claim
/// about a close is cross-checked on the other end: the ledger saying a
/// descriptor was released and the peer seeing EOF are two independent
/// answers, and only agreeing ones prove the lifecycle.
#[cfg(test)]
mod identified_descriptor_tests {
    use std::io::{ErrorKind, Read};
    use std::mem::MaybeUninit;
    use std::os::fd::IntoRawFd;
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use super::*;
    use crate::ipc::imsg::imsg_hdr;
    use crate::ipc::imsg_buffer::{ibuf, ibuf_fd_get, ibuf_fd_set, ibuf_free, ibuf_open};
    use crate::runtime::witness::live_counts;

    /// A client allocated the way the server allocates one, minus everything
    /// identification does not touch.
    struct IdentifyingClient {
        storage: Box<MaybeUninit<client>>,
    }

    impl IdentifyingClient {
        fn new() -> Self {
            let mut storage = Box::<MaybeUninit<client>>::new(MaybeUninit::zeroed());
            unsafe {
                let pointer = storage.as_mut_ptr();
                std::ptr::addr_of_mut!((*pointer).tty).write(crate::terminal::tty::tty::new());
                std::ptr::addr_of_mut!((*pointer).identified)
                    .write(OpaqueBox::new(IdentifiedDescriptors::default()));
                (*pointer).fd = -1;
            }
            Self { storage }
        }

        fn pointer(&mut self) -> *mut client {
            self.storage.as_mut_ptr()
        }

        /// Deliver one identification message carrying `descriptor`, or none
        /// at all, and report the raw number the server logged.
        fn identify(&mut self, slot: Slot, descriptor: Option<UnixStream>) -> ::core::ffi::c_int {
            let c = self.pointer();
            unsafe {
                let message = IdentifyMessage::new(descriptor);
                let identified = client_identified(c);
                let logged = server_client_receive_descriptor(
                    match slot {
                        Slot::Stdin => &mut identified.stdin,
                        Slot::Stdout => &mut identified.stdout,
                    },
                    message.as_ptr(),
                );
                assert_eq!(
                    message.remaining_fd(),
                    -1,
                    "the carrier must be left with nothing to close"
                );
                logged
            }
        }

        fn take(&mut self, slot: Slot) -> Option<Descriptor<OwnedFd>> {
            let c = self.pointer();
            unsafe {
                match slot {
                    Slot::Stdin => client_identified(c).stdin.take(),
                    Slot::Stdout => client_identified(c).stdout.take(),
                }
            }
        }

        fn holds(&mut self, slot: Slot) -> bool {
            let c = self.pointer();
            unsafe {
                match slot {
                    Slot::Stdin => client_identified(c).stdin.is_some(),
                    Slot::Stdout => client_identified(c).stdout.is_some(),
                }
            }
        }
    }

    impl Drop for IdentifyingClient {
        fn drop(&mut self) {
            // The server frees a client as a `client`, not as raw storage, so
            // the fixture has to drop the same fields the server would.
            let c = self.pointer();
            unsafe { std::ptr::drop_in_place(std::ptr::addr_of_mut!((*c).identified)) };
        }
    }

    #[derive(Clone, Copy)]
    enum Slot {
        Stdin,
        Stdout,
    }

    /// A real `imsg` over a real `ibuf`, which is where `imsg_get_fd` takes a
    /// received descriptor from and how it marks it as taken.
    struct IdentifyMessage {
        message: Box<imsg>,
        buffer: *mut ibuf,
    }

    impl IdentifyMessage {
        fn new(descriptor: Option<UnixStream>) -> Self {
            unsafe {
                let buffer = ibuf_open(0);
                assert!(!buffer.is_null(), "failed to allocate an identify buffer");
                if let Some(descriptor) = descriptor {
                    ibuf_fd_set(buffer, OwnedFd::from(descriptor).into_raw_fd());
                }
                let message = Box::new(imsg {
                    hdr: std::mem::zeroed::<imsg_hdr>(),
                    data: std::ptr::null_mut(),
                    buf: buffer,
                });
                Self { message, buffer }
            }
        }

        fn as_ptr(&self) -> *mut imsg {
            std::ptr::from_ref(self.message.as_ref()).cast_mut()
        }

        fn remaining_fd(&self) -> ::core::ffi::c_int {
            unsafe { ibuf_fd_get(self.buffer) }
        }
    }

    impl Drop for IdentifyMessage {
        fn drop(&mut self) {
            unsafe { ibuf_free(self.buffer) };
        }
    }

    fn socket_pair() -> (UnixStream, UnixStream) {
        UnixStream::pair().expect("failed to create an identify socket pair")
    }

    fn assert_open(peer: &mut UnixStream) {
        peer.set_nonblocking(true)
            .expect("failed to make the identify peer nonblocking");
        let error = peer
            .read(&mut [0_u8; 1])
            .expect_err("the descriptor was closed while the client still owned it");
        assert_eq!(error.kind(), ErrorKind::WouldBlock);
    }

    fn assert_closed(peer: &mut UnixStream) {
        peer.set_nonblocking(false)
            .expect("failed to make the identify peer blocking");
        peer.set_read_timeout(Some(Duration::from_secs(5)))
            .expect("failed to bound the identify peer read");
        assert_eq!(
            peer.read(&mut [0_u8; 1])
                .expect("identify peer read failed"),
            0,
            "the descriptor was reported closed but the peer saw no EOF"
        );
    }

    /// Either arrival order leaves the client owning both descriptors, because
    /// each message fills its own slot.
    #[test]
    fn both_identify_orders_leave_the_client_owning_both_descriptors() {
        for order in [[Slot::Stdin, Slot::Stdout], [Slot::Stdout, Slot::Stdin]] {
            let baseline = live_counts().descriptors;
            let mut client = IdentifyingClient::new();
            let (first, mut first_peer) = socket_pair();
            let (second, mut second_peer) = socket_pair();

            client.identify(order[0], Some(first));
            client.identify(order[1], Some(second));
            assert_eq!(live_counts().descriptors, baseline + 2);
            assert!(client.holds(Slot::Stdin) && client.holds(Slot::Stdout));
            assert_open(&mut first_peer);
            assert_open(&mut second_peer);

            drop(client);
            assert_eq!(live_counts().descriptors, baseline);
            assert_closed(&mut first_peer);
            assert_closed(&mut second_peer);
        }
    }

    /// A second `MSG_IDENTIFY_STDIN` still wins, as it does upstream, but the
    /// descriptor it displaces is closed here instead of being left open with
    /// nothing naming it.
    #[test]
    fn a_repeated_identify_closes_the_descriptor_it_replaces() {
        let baseline = live_counts().descriptors;
        let mut client = IdentifyingClient::new();
        let (first, mut first_peer) = socket_pair();
        let (second, mut second_peer) = socket_pair();

        client.identify(Slot::Stdin, Some(first));
        client.identify(Slot::Stdin, Some(second));
        assert_eq!(
            live_counts().descriptors,
            baseline + 1,
            "the replaced descriptor is still being counted"
        );
        assert_closed(&mut first_peer);
        assert_open(&mut second_peer);

        drop(client);
        assert_closed(&mut second_peer);
        assert_eq!(live_counts().descriptors, baseline);
    }

    /// A message with no descriptor empties the slot, and emptying it is what
    /// closes whatever was there: nothing would name it afterwards.
    #[test]
    fn an_identify_without_a_descriptor_closes_the_one_it_clears() {
        let baseline = live_counts().descriptors;
        let mut client = IdentifyingClient::new();
        let (stdin, mut peer) = socket_pair();

        assert!(client.identify(Slot::Stdin, Some(stdin)) >= 0);
        assert_eq!(
            client.identify(Slot::Stdin, None),
            -1,
            "a message with no descriptor logs -1, as upstream does"
        );
        assert!(!client.holds(Slot::Stdin));
        assert_eq!(live_counts().descriptors, baseline);
        assert_closed(&mut peer);
    }

    /// Handing a descriptor to a native owner must not close it: the TTY
    /// resource and the control endpoints both take the bare descriptor and
    /// witness it themselves from there.
    #[test]
    fn handing_a_descriptor_on_leaves_it_open_for_its_new_owner() {
        let baseline = live_counts().descriptors;
        let mut client = IdentifyingClient::new();
        let (stdin, mut peer) = socket_pair();
        client.identify(Slot::Stdin, Some(stdin));

        let handed_on = client
            .take(Slot::Stdin)
            .expect("identification parked no descriptor")
            .release_ownership();
        assert_eq!(
            live_counts().descriptors,
            baseline,
            "a handed-over descriptor must stop being counted here"
        );
        assert_open(&mut peer);

        drop(handed_on);
        assert_closed(&mut peer);
    }

    /// Why these descriptors are witnessed instead of read out of the client:
    /// a client can leave every table that names it while still holding what
    /// identification gave it, and a walk over those tables would report zero.
    #[test]
    fn a_descriptor_outliving_its_client_is_still_counted() {
        let baseline = live_counts().descriptors;
        let mut client = IdentifyingClient::new();
        let (stdin, mut peer) = socket_pair();
        client.identify(Slot::Stdin, Some(stdin));

        // The client is gone from anything that could be walked, but the
        // descriptor it never handed on is still open.
        let orphaned = client.take(Slot::Stdin);
        drop(client);
        assert_eq!(
            live_counts().descriptors,
            baseline + 1,
            "a retained descriptor must survive the loss of its owner table"
        );
        assert_open(&mut peer);

        drop(orphaned);
        assert_eq!(live_counts().descriptors, baseline);
        assert_closed(&mut peer);
    }
}
