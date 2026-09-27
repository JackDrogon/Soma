use crate::app::core::{CoreHandle, DeferredFree};
use crate::app::file::{
    file_fire_done, file_keys, file_pending_bytes, file_print_fmt, file_read_data, file_read_done,
    file_write_done, file_write_ready,
};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_from_client, cmd_find_from_mouse};
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::command::cmd_queue::cmdq_get_command;
use crate::command::cmd_queue::{cmdq_append, cmdq_error_fmt, cmdq_get_client};
use crate::config::cfg::cfg_client;
use crate::config::key_bindings::{
    key_bindings_dispatch, key_bindings_get, key_bindings_get_table, key_bindings_unref_table,
};
use crate::config::options::OptionStore;
use crate::environment::{self as environment, Environment, EnvironmentValue};
use crate::format::{
    format_create, format_create_no_jobs, format_defaults, format_expand, format_expand_time, format_free,
    format_lost_client,
};
use crate::ipc::owned::PeerMessage;
use crate::mux::model::{ClientKey, FileScope};
pub use crate::mux::session::session;
use crate::mux::session::{session_find_by_id, session_theme_changed, session_update_activity};
use crate::mux::window::{
    PaneFlags, window_get_active_at, window_pane_clear_resizes, window_pane_contains, window_pane_drain_input,
    window_pane_find_by_id, window_pane_get_new_data, window_pane_get_pane_lines, window_pane_get_pane_status,
    window_pane_has_prompt, window_pane_input_len, window_pane_is_floating, window_pane_is_visible,
    window_pane_key, window_pane_paste, window_pane_scrollbar_overlay, window_pane_scrollbar_overlay_visible,
    window_pane_scrollbar_reserve, window_pane_scrollbar_show, window_pane_scrollbar_start_timer,
    window_pane_scrollbar_visible, window_pane_send_resize, window_pane_send_theme_update, window_pane_set_mode,
    window_pane_set_read_enabled, window_pane_status_get_range, window_pane_tree_first, window_pane_tree_next,
    window_redraw_active_switch, window_set_active_pane, window_update_focus, window_winlinks_first,
    window_winlinks_next, windows_first, windows_next, winlink_find_by_index,
};
pub use crate::mux::window::{
    pane_lines, visible_range, visible_ranges, window, window_mode_entry, window_pane, window_pane_offset,
    window_pane_resize, window_pane_resizes, winlink,
};
use crate::mux::{PaneId, SessionId};
use crate::platform::opaque::{OpaqueBox, OpaqueCString};
pub use crate::process::proc::{msgtype, tmuxpeer};
use crate::process::proc::{proc_add_peer, proc_kill_peer, proc_remove_peer, proc_send};
use crate::runtime::buffer::Buffer;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::io::{ModelLink, UnregisteredResource};
use crate::runtime::witness::Descriptor;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen::{Screen, progress_bar};
use crate::terminal::style::RangeType;
pub use crate::terminal::style::{format_tree, style_range};
pub use crate::terminal::tty::tty;
use crate::terminal::tty::{
    TtyFlags, tty_block_maybe, tty_close, tty_cursor, tty_drive, tty_free, tty_handle_deadline, tty_init,
    tty_invalidate, tty_margin_off, tty_open, tty_output_len, tty_region_off, tty_repeat_requests, tty_reset,
    tty_resize, tty_send_requests, tty_set_path, tty_set_progress_bar, tty_set_title, tty_start_tty,
    tty_stop_tty, tty_submit_output, tty_sync_end, tty_update_client_offset, tty_update_mode, tty_window_offset,
};
use crate::terminal::tty_driver::{TtyDriverEvent, TtyTerminalCause};
use crate::terminal::tty_keys::MouseEvent;
pub use crate::ui::prompt::prompt_key_result;
pub use crate::ui::status::status_line;
use crate::ui::status::{
    status_at_line, status_free, status_get_range, status_handle_deadline, status_init, status_line_size,
    status_message_clear, status_prompt_clear, status_prompt_cursor, status_timer_start,
};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, OwnedFd};
use std::ptr;
use std::time::Duration;
use tokio::time::Instant;

use crate::command::arguments::args_from_vector;
pub use crate::command::arguments::cmd_list;
use crate::command::cmd::{CmdEntryFlags, CmdError, CmdFlow, CmdResult, cmd_list_all_have};
use crate::command::cmd_parse::cmd_parse_from_arguments;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::command::cmd_queue::cmdq_list;
pub use crate::config::key_bindings::{KeyBinding, KeyTable};
pub use crate::control::control_state;
pub use crate::terminal::input::input_request;
use crate::terminal::input::{input_cancel_requests, input_handle_deadline};
pub use crate::terminal::tty::tty_code_code;
pub use crate::ui::prompt::prompt;
pub use crate::ui::screen_redraw::redraw_scene;

use crate::config::options::{options_get_command, options_get_number, options_get_string, options_set_number};

use crate::app::server::clients as server_clients;
use crate::app::server_fn::{
    server_destroy_pane, server_kill_pane, server_redraw_client, server_redraw_window_borders,
    server_status_client, server_status_window,
};
use crate::control::{
    control_all_done, control_discard, control_discard_all, control_pane_offset, control_ready,
    control_reset_offsets, control_start, control_stop, control_write_fmt,
};
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_client, event_payload_set_int, event_payload_set_pane,
    event_payload_set_session, event_payload_set_target, event_payload_set_uint, event_payload_set_window,
};
use crate::events::{events_fire, events_fire_client};
use crate::mux::alerts::alerts_check_session;
use crate::mux::names::check_window_name;
use crate::mux::resize::{recalculate_size, resize_window};

use crate::mux::window::window_pane_prompt_key;
use crate::mux::window_visible::window_visible_ranges;
use crate::terminal::tty_term::tty_term_has;
use crate::ui::menu::{menu_close, menu_get_cursor, menu_key, menu_screen};
use crate::ui::popup::popup_data;
use crate::ui::prompt::prompt_free;
use crate::ui::screen_redraw::{redraw_free_scene, redraw_pane, redraw_pane_scrollbar, redraw_screen};
use crate::ui::status::status_prompt_key;
use crate::ui::window_copy::window_copy_add;

use crate::app::log::{fatal, log_debug, log_get_level};
use crate::app::server::{current_time, server_proc, server_update_socket};
use crate::app::server_fn::server_check_unattached;
use crate::app::tmux::{checkshell, find_home, global_options, global_s_options, setblocking};
use crate::command::cmd::{cmd_free_argv, cmd_unpack_argv};
use crate::command::cmd_queue::{cmdq_free, cmdq_get_error, cmdq_insert_after, cmdq_new};
use crate::config::cfg::{cfg_finished, start_cfg};
use crate::config::key_string::key_to_cstring;
use crate::mux::resize::recalculate_sizes;
use crate::mux::window_visible::window_position_is_visible;
pub use crate::platform::libc_bindings::{
    __suseconds_t, __time_t, pid_t, size_t, time_t, timeval, u_int, uint64_t,
};
use crate::platform::libc_bindings::{
    access, free, gettimeofday, isatty, memcpy, sscanf, strchr, strcmp, strlcat, strlen, strsep, ttyname,
};
use crate::platform::xmalloc::{xasprintf, xcalloc, xmalloc, xreallocarray, xrecallocarray, xsnprintf, xstrdup};
use crate::terminal::colour::{Colour, ThemeColour};
use crate::terminal::tty_features::tty_get_features;
use crate::terminal::tty_term::tty_term_free_list;
use crate::terminal::utf8::{utf8_sanitize, utf8_stravisx};
use crate::ui::window_copy::window_view_mode;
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
    pub environ: *mut Environment,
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
    pub click_event: MouseEvent,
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
    pub keytable: *mut KeyTable,
    pub last_key: Key,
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
    /// Resolved value of each `ThemeColour`; never itself a theme colour.
    pub theme_colours: [Colour; ThemeColour::COUNT],
    pub pan_window: *mut ::core::ffi::c_void,
    pub pan_ox: u_int,
    pub pan_oy: u_int,
    pub overlay_check: overlay_check_cb,
    pub overlay_mode: overlay_mode_cb,
    pub overlay_draw: overlay_draw_cb,
    pub overlay_key: overlay_key_cb,
    pub overlay_free: overlay_free_cb,
    pub overlay_resize: overlay_resize_cb,
    pub overlay_data: *mut popup_data,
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
    let handle: &'a mut OpaqueBox<IdentifiedDescriptors> = &mut *ptr::addr_of_mut!((*c).identified);
    &mut **handle
}

#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_11 {
    pub tqe_next: *mut client,
    pub tqe_prev: *mut *mut client,
}
pub type overlay_resize_cb = Option<unsafe extern "C" fn(*mut client, *mut popup_data) -> ()>;
pub type overlay_free_cb = Option<unsafe extern "C" fn(*mut client, *mut popup_data) -> ()>;
pub type overlay_key_cb = Option<unsafe extern "C" fn(*mut client, *mut popup_data, *mut key_event) -> i32>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct key_event {
    pub client: *mut client,
    pub key: Key,
    pub m: MouseEvent,
    pub buf: *mut ::core::ffi::c_char,
    pub len: size_t,
}
pub use crate::config::key_string::Key;
use crate::config::key_string::KeyModifiers;
use crate::config::key_string::{KeyType, MouseLocation};
pub type overlay_draw_cb = Option<unsafe extern "C" fn(*mut client, *mut popup_data) -> ()>;
pub type overlay_mode_cb =
    Option<unsafe extern "C" fn(*mut client, *mut popup_data, *mut u32, *mut u32) -> *mut Screen>;
pub type overlay_check_cb =
    Option<unsafe extern "C" fn(*mut client, *mut popup_data, u32, u32, u32) -> *mut visible_ranges>;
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
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{_PATH_BSHELL, _PATH_TTY, X_OK};
pub use crate::platform::libc_bindings::{EINTR, STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO, UINT_MAX};
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NOSLASH, VIS_OCTAL};
pub const KEYC_CLICK_TIMEOUT: i32 = 300 as i32;
pub const KEYC_MOUSE_LOCATION_SHIFT: i32 = 0 as i32;
pub const KEYC_MOUSE_BUTTON_SHIFT: i32 = 8 as i32;
pub const WINDOW_RESIZE: i32 = 0x20 as i32;
pub const WINLINK_BELL: i32 = 0x1 as i32;
pub const WINLINK_ACTIVITY: i32 = 0x2 as i32;
pub const WINLINK_SILENCE: i32 = 0x4 as i32;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINDOW_SIZE_LATEST: i32 = 3 as i32;
pub const PANE_STATUS_OFF: i32 = 0 as i32;
pub const PANE_STATUS_TOP: i32 = 1 as i32;
pub const PANE_STATUS_BOTTOM: i32 = 2 as i32;
pub const PANE_SCROLLBARS_MODAL: i32 = 1 as i32;
pub const PANE_SCROLLBARS_AUTOHIDE: i32 = 3 as i32;
pub const PANE_SCROLLBARS_RIGHT: i32 = 0 as i32;
pub const PANE_SCROLLBARS_LEFT: i32 = 1 as i32;
pub const MOUSE_MASK_BUTTONS: i32 = 195 as i32;
pub const MOUSE_MASK_SHIFT: i32 = 4 as i32;
pub const MOUSE_MASK_META: i32 = 8 as i32;
pub const MOUSE_MASK_CTRL: i32 = 16 as i32;
pub const MOUSE_MASK_DRAG: i32 = 32 as i32;
pub const MOUSE_WHEEL_UP: i32 = 64 as i32;
pub const MOUSE_WHEEL_DOWN: i32 = 65 as i32;
pub const MOUSE_BUTTON_1: i32 = 0 as i32;
pub const MOUSE_BUTTON_2: i32 = 1 as i32;
pub const MOUSE_BUTTON_3: i32 = 2 as i32;
pub const MOUSE_BUTTON_6: i32 = 66 as i32;
pub const MOUSE_BUTTON_7: i32 = 67 as i32;
pub const MOUSE_BUTTON_8: i32 = 128 as i32;
pub const MOUSE_BUTTON_9: i32 = 129 as i32;
pub const MOUSE_BUTTON_10: i32 = 130 as i32;
pub const MOUSE_BUTTON_11: i32 = 131 as i32;
pub const CLIENT_PASTE_TIME_LIMIT: i32 = 5 as i32;
pub const CLIENT_TERMINAL: i32 = 0x1 as i32;
pub const CLIENT_EXIT: i32 = 0x4 as i32;
pub const CLIENT_REDRAWWINDOW: i32 = 0x8 as i32;
pub const CLIENT_REDRAWSTATUS: i32 = 0x10 as i32;
pub const CLIENT_REPEAT: i32 = 0x20 as i32;
pub const CLIENT_SUSPENDED: i32 = 0x40 as i32;
pub const CLIENT_ATTACHED: i32 = 0x80 as i32;
pub const CLIENT_EXITED: i32 = 0x100 as i32;
pub const CLIENT_DEAD: i32 = 0x200 as i32;
pub const CLIENT_REDRAWBORDERS: i32 = 0x400 as i32;
pub const CLIENT_READONLY: i32 = 0x800 as i32;
pub const CLIENT_CONTROL: i32 = 0x2000 as i32;
pub const CLIENT_FOCUSED: i32 = 0x8000 as i32;
pub const CLIENT_UTF8: i32 = 0x10000 as i32;
pub const CLIENT_IGNORESIZE: i32 = 0x20000 as i32;
pub const CLIENT_IDENTIFIED: i32 = 0x40000 as i32;
pub const CLIENT_STATUSFORCE: i32 = 0x80000 as i32;
pub const CLIENT_DOUBLECLICK: i32 = 0x100000 as i32;
pub const CLIENT_TRIPLECLICK: i32 = 0x200000 as i32;
pub const CLIENT_REDRAWSTATUSALWAYS: i32 = 0x1000000 as i32;
pub const CLIENT_REDRAWOVERLAY: i32 = 0x2000000 as i32;
pub const CLIENT_CONTROL_NOOUTPUT: i32 = 0x4000000 as i32;
pub const CLIENT_REDRAWMENU: i32 = 0x20000000 as i32;
pub const CLIENT_REDRAWSCROLLBARS: u64 = 0x80000000 as u64;
pub const CLIENT_CONTROL_PAUSEAFTER: u64 = 0x100000000 as u64;
pub const CLIENT_CONTROL_WAITEXIT: u64 = 0x200000000 as u64;
pub const CLIENT_CONTROL_NEWLAYOUTS: u64 = 0x800000000 as u64;
pub const CLIENT_BRACKETPASTING: u64 = 0x1000000000 as u64;
pub const CLIENT_ASSUMEPASTING: u64 = 0x2000000000 as u64;
pub const CLIENT_NO_DETACH_ON_DESTROY: u64 = 0x8000000000 as u64;
pub const CLIENT_ALLREDRAWFLAGS: i32 = CLIENT_REDRAWWINDOW
    | CLIENT_REDRAWSTATUS
    | CLIENT_REDRAWSTATUSALWAYS
    | CLIENT_REDRAWBORDERS
    | CLIENT_REDRAWOVERLAY
    | CLIENT_REDRAWMENU;
pub const CLIENT_UNATTACHEDFLAGS: i32 = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const CLIENT_NODETACHFLAGS: i32 = CLIENT_DEAD | CLIENT_EXIT;
pub const FORMAT_NOJOBS: i32 = 0x4 as i32;
pub const FORMAT_NONE: i32 = 0 as i32;

unsafe fn server_client_core(c: *mut client) -> (CoreHandle, ClientKey) {
    (
        (*c).core_handle
            .expect("client missing core handle"),
        (*c).model_key
            .expect("client missing model key"),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_how_many() -> u_int {
    let mut c: *mut client = ptr::null_mut();
    let mut n: u32 = 0;
    n = 0 as u32;
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c)
            .session
            .is_null()
            && !(*c).flags & CLIENT_UNATTACHEDFLAGS as u64 != 0
        {
            n += 1;
        }
        c = (*c)
            .entry
            .tqe_next;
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
    mut data: *mut popup_data,
) {
    let (core, key) = server_client_core(c);
    let owner = DeadlineOwner::Client(key);
    if (*c)
        .overlay_draw
        .is_some()
    {
        server_client_clear_overlay(c);
    }
    core.disarm(owner, DeadlineKind::ClientOverlay);
    if delay != 0 as u32 {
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
    if (*c)
        .overlay_check
        .is_none()
    {
        (*c).tty
            .flags |= TtyFlags::FREEZE;
    }
    if (*c)
        .overlay_mode
        .is_none()
    {
        (*c).tty
            .flags |= TtyFlags::NO_CURSOR;
    }
    let client = &*c;
    let session = &*client.session;
    let current_winlink = &*session.current();
    window_update_focus(current_winlink.window());
    server_redraw_client(c);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_clear_overlay(mut c: *mut client) {
    if (*c)
        .overlay_draw
        .is_none()
    {
        return;
    }
    let (core, key) = server_client_core(c);
    core.disarm(DeadlineOwner::Client(key), DeadlineKind::ClientOverlay);
    if (*c)
        .overlay_free
        .is_some()
    {
        (*c).overlay_free
            .expect("non-null function pointer")(c, (*c).overlay_data);
    }
    (*c).overlay_check = None;
    (*c).overlay_mode = None;
    (*c).overlay_draw = None;
    (*c).overlay_key = None;
    (*c).overlay_free = None;
    (*c).overlay_resize = None;
    (*c).overlay_data = ptr::null_mut();
    (*c).tty
        .flags &= !(TtyFlags::FREEZE | TtyFlags::NO_CURSOR);
    if !(*c)
        .session
        .is_null()
    {
        let client = &*c;
        let session = &*client.session;
        let current_winlink = &*session.current();
        window_update_focus(current_winlink.window());
    }
    server_redraw_client(c);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_ranges_is_empty(mut r: *mut visible_ranges) -> ::core::ffi::c_int {
    let mut i: u32 = 0;
    i = 0 as u32;
    while i < (*r).used {
        let ranges = &*r;
        let range = &*ranges
            .ranges
            .offset(i as isize);
        if range.nx != 0 as u32 {
            return 0 as i32;
        }
        i += 1;
    }
    return 1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_ensure_ranges(mut r: *mut visible_ranges, mut n: u_int) {
    if (*r).size >= n {
        return;
    }
    (*r).ranges = xrecallocarray(
        (*r).ranges as *mut ::core::ffi::c_void,
        (*r).size as usize,
        n as usize,
        size_of::<visible_range>(),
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
    let mut ox: u32 = 0;
    let mut onx: u32 = 0;
    // A popup dragged by a terminal-reported mouse position can reach the u32 edge.
    let bottom = y
        .wrapping_add(sy)
        .wrapping_sub(1);
    if py < y || py > bottom {
        server_client_ensure_ranges(r, 1 as u32);
        let ranges = &mut *r;
        let range = &mut *ranges
            .ranges
            .offset(0isize);
        range.px = px;
        range.nx = nx;
        (*r).used = 1 as u32;
        return;
    }
    server_client_ensure_ranges(r, 2 as u32);
    let ranges = &mut *r;
    let first_range = &mut *ranges
        .ranges
        .offset(0isize);
    if px < x {
        first_range.px = px;
        first_range.nx = x - px;
        if first_range.nx > nx {
            first_range.nx = nx;
        }
    } else {
        first_range.px = 0 as u32;
        first_range.nx = 0 as u32;
    }
    // A terminal-reported width can wrap the popup or redraw span.
    ox = x.wrapping_add(sx);
    if px > ox {
        ox = px;
    }
    onx = px.wrapping_add(nx);
    let second_range = &mut *ranges
        .ranges
        .offset(1isize);
    if onx > ox {
        second_range.px = ox;
        second_range.nx = onx - ox;
    } else {
        second_range.px = 0 as u32;
        second_range.nx = 0 as u32;
    }
    (*r).used = 2 as u32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_check_nested(mut c: *mut client) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = ptr::null_mut();
    let Some(envent) = environment::find_entry((*c).environ, b"TMUX\0".as_ptr() as *const ::core::ffi::c_char)
    else {
        return 0 as i32;
    };
    let value = match envent.value() {
        EnvironmentValue::Cleared => ptr::null(),
        EnvironmentValue::Value(value) => value.as_ptr(),
    };
    if *value as i32 == '\0' as i32 {
        return 0 as i32;
    }
    wp = window_pane_tree_first();
    while !wp.is_null() {
        if strcmp(
            (*wp)
                .tty
                .as_ptr(),
            (*c).ttyname,
        ) == 0 as i32
        {
            return 1 as i32;
        }
        wp = window_pane_tree_next(wp);
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_set_key_table(mut c: *mut client, mut name: *const ::core::ffi::c_char) {
    if name.is_null() {
        name = server_client_get_key_table(c);
    }
    key_bindings_unref_table((*c).keytable);
    (*c).keytable = key_bindings_get_table(name, true);
    let client = &mut *c;
    let key_table = &mut *client.keytable;
    key_table.add_reference();
    if gettimeofday(&raw mut key_table.activity_time, NULL) != 0 as i32 {
        fatal(b"gettimeofday failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
}
unsafe extern "C" fn server_client_key_table_activity_diff(mut c: *mut client) -> u64 {
    let mut diff: timeval = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let client = &*c;
    let key_table = &*client.keytable;
    diff.tv_sec = client
        .activity_time
        .tv_sec
        - key_table
            .activity_time
            .tv_sec;
    diff.tv_usec = client
        .activity_time
        .tv_usec
        - key_table
            .activity_time
            .tv_usec;
    if diff.tv_usec < 0 as __suseconds_t {
        diff.tv_sec -= 1;
        diff.tv_usec += 1000000 as __suseconds_t;
    }
    // Wraps like C: a negative activity delta is a u64 multiply modulo 2^64.
    let seconds = diff.tv_sec as u64;
    let millis = (diff.tv_usec as u64) / 1000;
    return seconds.wrapping_mul(1000) + millis;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_get_key_table(mut c: *mut client) -> *const ::core::ffi::c_char {
    let mut s: *mut session = (*c).session;
    let mut name: *const ::core::ffi::c_char = ptr::null();
    if s.is_null() {
        return b"root\0".as_ptr() as *const ::core::ffi::c_char;
    }
    name = options_get_string((*s).options, b"key-table\0".as_ptr() as *const ::core::ffi::c_char);
    if *name as i32 == '\0' as i32 {
        return b"root\0".as_ptr() as *const ::core::ffi::c_char;
    }
    return name;
}
unsafe extern "C" fn server_client_is_default_key_table(mut c: *mut client, mut table: *mut KeyTable) -> i32 {
    return (strcmp(
        (*table)
            .name()
            .as_ptr(),
        server_client_get_key_table(c),
    ) == 0 as i32) as i32;
}
pub(crate) unsafe fn server_client_create(
    mut fd: i32,
    driver: &mut crate::app::driver::RoleDriver,
) -> *mut client {
    setblocking(fd, 0 as i32);
    let core_handle = driver
        .io_context()
        .core_handle();
    server_client_create_inner(core_handle, |c| {
        proc_add_peer(server_proc, fd, Some(server_client_dispatch), c as *mut ::core::ffi::c_void, driver)
    })
}

pub(crate) unsafe fn server_client_create_connection(
    connection: crate::ipc::owned::AcceptedConnection,
    driver: &mut crate::app::driver::RoleDriver,
) -> *mut client {
    let core_handle = driver
        .io_context()
        .core_handle();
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
    let mut c: *mut client = ptr::null_mut();
    let mut allocation = Box::<MaybeUninit<client>>::new(MaybeUninit::zeroed());
    c = allocation.as_mut_ptr();
    ptr::addr_of_mut!((*c).tty).write(tty::new());
    ptr::addr_of_mut!((*c).identified).write(OpaqueBox::new(IdentifiedDescriptors::default()));
    ptr::addr_of_mut!((*c).message_string).write(None);
    c = Box::into_raw(allocation).cast::<client>();
    let model_key = core_handle
        .with_registry(|registry| registry.try_register_client(ptr::NonNull::new_unchecked(c)))
        .unwrap_or_else(|_| fatal(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char));
    let [repeat_order, click_order, exit_order, overlay_order] = [(); 4].map(|()| {
        core_handle
            .allocate_deadline_order()
            .unwrap_or_else(|_| {
                fatal(
                    b"client deadline order allocation failed\0"
                        .as_ptr()
                        .cast(),
                )
            })
    });
    let [status_order, message_order, format_cycle_order] = [(); 3].map(|()| {
        core_handle
            .allocate_deadline_order()
            .unwrap_or_else(|_| {
                fatal(
                    b"client deadline order allocation failed\0"
                        .as_ptr()
                        .cast(),
                )
            })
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
    (*c).references = 1 as i32;
    (*c).peer = add_peer(c);
    if gettimeofday(&raw mut (*c).creation_time, NULL) != 0 as i32 {
        fatal(b"gettimeofday failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    memcpy(
        &raw mut (*c).activity_time as *mut ::core::ffi::c_void,
        &raw mut (*c).creation_time as *const ::core::ffi::c_void,
        size_of::<timeval>(),
    );
    (*c).environ = environment::environ_create();
    (*c).fd = -1 as i32;
    (*c).queue = cmdq_new();
    (*c).theme_colours = [Colour::Default; ThemeColour::COUNT];
    (*c).theme = client_theme::THEME_UNKNOWN;
    status_init(c);
    (*c).flags |= CLIENT_FOCUSED as u64;
    (*c).keytable = key_bindings_get_table(b"root\0".as_ptr() as *const ::core::ffi::c_char, true);
    let client = &mut *c;
    let key_table = &mut *client.keytable;
    key_table.add_reference();
    (*c).click_wp = -1 as i32;
    (*c).input_requests
        .tqh_first = ptr::null_mut();
    (*c).input_requests
        .tqh_last = &raw mut (*c)
        .input_requests
        .tqh_first;
    (*c).entry
        .tqe_next = ptr::null_mut();
    (*c).entry
        .tqe_prev = server_clients.tqh_last;
    *server_clients.tqh_last = c;
    server_clients.tqh_last = &raw mut (*c)
        .entry
        .tqe_next;
    log_debug(b"new client %p\0".as_ptr() as *const ::core::ffi::c_char, c);
    return c;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_open(
    mut c: *mut client,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut ttynam: *const ::core::ffi::c_char = _PATH_TTY.as_ptr();
    if (*c).flags & CLIENT_CONTROL as u64 != 0 {
        return 0 as i32;
    }
    if strcmp((*c).ttyname, ttynam) == 0 as i32
        || (isatty(STDIN_FILENO) != 0
            && {
                ttynam = ttyname(STDIN_FILENO);
                !ttynam.is_null()
            }
            && strcmp((*c).ttyname, ttynam) == 0 as i32
            || isatty(STDOUT_FILENO) != 0
                && {
                    ttynam = ttyname(STDOUT_FILENO);
                    !ttynam.is_null()
                }
                && strcmp((*c).ttyname, ttynam) == 0 as i32
            || isatty(STDERR_FILENO) != 0
                && {
                    ttynam = ttyname(STDERR_FILENO);
                    !ttynam.is_null()
                }
                && strcmp((*c).ttyname, ttynam) == 0 as i32)
    {
        xasprintf(cause, b"can't use %s\0".as_ptr() as *const ::core::ffi::c_char, (*c).ttyname);
        return -1 as i32;
    }
    if (*c).flags & CLIENT_TERMINAL as u64 == 0 {
        *cause = xstrdup(b"not a terminal\0".as_ptr() as *const ::core::ffi::c_char);
        return -1 as i32;
    }
    if tty_open(&raw mut (*c).tty, cause) != 0 as i32 {
        return -1 as i32;
    }
    return 0 as i32;
}
unsafe extern "C" fn server_client_attached_lost(mut c: *mut client) {
    let mut s: *mut session = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    let mut r#loop: *mut client = ptr::null_mut();
    let mut found: *mut client = ptr::null_mut();
    log_debug(b"lost attached client %p\0".as_ptr() as *const ::core::ffi::c_char, c);
    w = windows_first();
    while !w.is_null() {
        if (*w).latest == c as *mut ::core::ffi::c_void {
            found = ptr::null_mut();
            r#loop = server_clients.tqh_first;
            while !r#loop.is_null() {
                s = (*r#loop).session;
                let linked_window = if r#loop == c || s.is_null() {
                    ptr::null_mut()
                } else {
                    let session = &*s;
                    let current_winlink = &*session.current();
                    current_winlink.window()
                };
                if r#loop != c && !s.is_null() && linked_window == w {
                    if found.is_null()
                        || if (*r#loop)
                            .activity_time
                            .tv_sec
                            == (*found)
                                .activity_time
                                .tv_sec
                        {
                            ((*r#loop)
                                .activity_time
                                .tv_usec
                                > (*found)
                                    .activity_time
                                    .tv_usec) as i32
                        } else {
                            ((*r#loop)
                                .activity_time
                                .tv_sec
                                > (*found)
                                    .activity_time
                                    .tv_sec) as i32
                        } != 0
                    {
                        found = r#loop;
                    }
                }
                r#loop = (*r#loop)
                    .entry
                    .tqe_next;
            }
            if !found.is_null() {
                server_client_update_latest(found);
            }
        }
        w = windows_next(w);
    }
}
unsafe extern "C" fn server_client_fire_session_changed(mut c: *mut client, mut old: *mut session) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    ep = event_payload_create();
    cmd_find_from_client(&mut target, c, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char, c);
    let session = target.session();
    if !session.is_null() {
        event_payload_set_session(ep, c"session".as_ptr(), session);
        event_payload_set_session(ep, c"new_session".as_ptr(), session);
    }
    if !old.is_null() {
        event_payload_set_session(ep, b"old_session\0".as_ptr() as *const ::core::ffi::c_char, old);
    }
    let window = target.window();
    if !window.is_null() {
        event_payload_set_window(ep, c"window".as_ptr(), window);
    }
    let winlink = target.winlink();
    if !winlink.is_null() {
        event_payload_set_int(ep, c"window_index".as_ptr(), (*winlink).idx);
    } else if target.index != -1 {
        event_payload_set_int(ep, c"window_index".as_ptr(), target.index);
    }
    let pane = target.pane();
    if !pane.is_null() {
        event_payload_set_pane(ep, c"pane".as_ptr(), pane);
    }
    events_fire(b"client-session-changed\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
unsafe extern "C" fn server_client_fire_resized(mut c: *mut client, mut old_sx: u32, mut old_sy: u32) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    ep = event_payload_create();
    cmd_find_from_client(&mut target, c, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char, c);
    let session = target.session();
    if !session.is_null() {
        event_payload_set_session(ep, c"session".as_ptr(), session);
    }
    let window = target.window();
    if !window.is_null() {
        event_payload_set_window(ep, c"window".as_ptr(), window);
    }
    let winlink = target.winlink();
    if !winlink.is_null() {
        event_payload_set_int(ep, c"window_index".as_ptr(), (*winlink).idx);
    } else if target.index != -1 {
        event_payload_set_int(ep, c"window_index".as_ptr(), target.index);
    }
    let pane = target.pane();
    if !pane.is_null() {
        event_payload_set_pane(ep, c"pane".as_ptr(), pane);
    }
    event_payload_set_uint(
        ep,
        b"width\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).tty
            .width,
    );
    event_payload_set_uint(
        ep,
        b"height\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).tty
            .height,
    );
    event_payload_set_uint(ep, b"old_width\0".as_ptr() as *const ::core::ffi::c_char, old_sx);
    event_payload_set_uint(ep, b"old_height\0".as_ptr() as *const ::core::ffi::c_char, old_sy);
    events_fire(b"client-resized\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_set_session(mut c: *mut client, mut s: *mut session) {
    let mut old: *mut session = (*c).session;
    if !s.is_null()
        && !(*c)
            .session
            .is_null()
        && (*c).session != s
    {
        (*c).last_session = (*c).session;
    } else if s.is_null() {
        (*c).last_session = ptr::null_mut();
    }
    (*c).session = s;
    (*c).flags |= CLIENT_FOCUSED as u64;
    if !old.is_null() {
        let old_session = &*old;
        let old_current = old_session.current();
        if !old_current.is_null() {
            let old_winlink = &*old_current;
            window_update_focus(old_winlink.window());
        }
    }
    if !s.is_null() {
        let session = &mut *s;
        let current_winlink_pointer = session.current();
        let current_winlink = &mut *current_winlink_pointer;
        let window_pointer = current_winlink.window();
        let window = &mut *window_pointer;
        window.latest = c as *mut ::core::ffi::c_void;
        recalculate_sizes();
        window_update_focus(window_pointer);
        session_update_activity(s, ptr::null_mut());
        session_theme_changed(s);
        let session = &mut *s;
        session.set_attached_time();
        let current_winlink = &mut *session.current();
        current_winlink.flags &= !WINLINK_ALERTFLAGS;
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
    let client = &*c;
    let terminal_is_open = if client.flags & CLIENT_TERMINAL as u64 == 0 {
        false
    } else {
        let native_tty = &*client
            .tty
            .native;
        native_tty.lifecycle != crate::terminal::tty::TtyNativeLifecycle::Closed
    };
    if terminal_is_open {
        (*c).flags |= CLIENT_DEAD as u64;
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
        cfg_client = ptr::null_mut();
    }
    (*c).flags |= CLIENT_DEAD as u64;
    let (core, key) = server_client_core(c);
    core.remove_deadline_owner(DeadlineOwner::Client(key));
    server_client_clear_overlay(c);
    status_prompt_clear(c);
    status_message_clear(c);
    let scope = FileScope::Client(key);
    for file in file_keys(core, scope) {
        file_fire_done(core, file, EINTR);
    }
    let client = &mut *c;
    if !client
        .entry
        .tqe_next
        .is_null()
    {
        let next_client = &mut *client
            .entry
            .tqe_next;
        next_client
            .entry
            .tqe_prev = client
            .entry
            .tqe_prev;
    } else {
        server_clients.tqh_last = client
            .entry
            .tqe_prev;
    }
    *client
        .entry
        .tqe_prev = client
        .entry
        .tqe_next;
    log_debug(b"lost client %p\0".as_ptr() as *const ::core::ffi::c_char, c);
    if (*c).flags & CLIENT_ATTACHED as u64 != 0 {
        server_client_attached_lost(c);
        events_fire_client(b"client-detached\0".as_ptr() as *const ::core::ffi::c_char, c);
    }
    if !(*c)
        .name
        .is_null()
        && (*c).flags & (CLIENT_CONTROL | CLIENT_TERMINAL) as u64 != 0
    {
        events_fire_client(b"client-closed\0".as_ptr() as *const ::core::ffi::c_char, c);
    }
    if (*c).flags & CLIENT_CONTROL as u64 != 0 {
        control_stop(c);
    }
    if (*c).flags & CLIENT_TERMINAL as u64 != 0 {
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
    (*c).peer = ptr::null_mut();
    // A control client that got as far as `control_start` hands the rest of
    // teardown to the endpoint close barrier, which ends in `control_finalize`
    // releasing this reference through `server_client_control_closed`. A
    // client that died before that -- an identification cut short, say -- has
    // no barrier to wait for and still owns whatever it was given, so it
    // finishes here.
    if !(*c)
        .control_state
        .is_null()
    {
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
    assert!((*c).flags & CLIENT_CONTROL as u64 != 0);
    assert!((*c).teardown_started != 0);
    assert!(
        (*c).control_state
            .is_null()
    );
    assert!(
        client_identified(c)
            .stdin
            .is_none()
    );
    assert!(
        client_identified(c)
            .stdout
            .is_none()
    );
    server_client_unref(c);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_unref(mut c: *mut client) {
    log_debug(b"unref client %p (%d references)\0".as_ptr() as *const ::core::ffi::c_char, c, (*c).references);
    (*c).references -= 1;
    if (*c).references == 0 as i32 {
        let (core, key) = server_client_core(c);
        core.try_defer_free(DeferredFree::Client(key))
            .unwrap_or_else(|_| {
                fatal(
                    b"client deferred free queue is full\0"
                        .as_ptr()
                        .cast(),
                )
            });
    }
}
pub(crate) unsafe fn server_client_free_deferred(mut c: *mut client) {
    log_debug(b"free client %p (%d references)\0".as_ptr() as *const ::core::ffi::c_char, c, (*c).references);
    redraw_free_scene((*c).redraw_scene);
    cmdq_free((*c).queue);
    if (*c).references == 0 as i32 {
        free((*c).name as *mut ::core::ffi::c_void);
        free((*c).user as *mut ::core::ffi::c_void);
        let core_handle = (*c)
            .core_handle
            .expect("client missing core handle");
        let model_key = (*c)
            .model_key
            .expect("client missing model key");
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
    if s.is_null() || (*c).flags & CLIENT_UNATTACHEDFLAGS as u64 != 0 {
        return;
    }
    tty_stop_tty(&raw mut (*c).tty);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_detach(mut c: *mut client, mut msgtype_0: msgtype) {
    let mut s: *mut session = (*c).session;
    if s.is_null() || (*c).flags & CLIENT_NODETACHFLAGS as u64 != 0 {
        return;
    }
    (*c).flags |= CLIENT_EXIT as u64;
    (*c).exit_type = C2Rust_Unnamed_34::CLIENT_EXIT_DETACH;
    (*c).exit_msgtype = msgtype_0;
    (*c).exit_session = xstrdup(
        (*s).name
            .as_ptr(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_exec(mut c: *mut client, mut cmd: *const ::core::ffi::c_char) {
    let mut s: *mut session = (*c).session;
    let mut msg: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut shell: *const ::core::ffi::c_char = ptr::null();
    let mut cmdsize: usize = 0;
    let mut shellsize: usize = 0;
    if *cmd as i32 == '\0' as i32 {
        return;
    }
    cmdsize = strlen(cmd) + 1;
    if !s.is_null() {
        shell = options_get_string((*s).options, b"default-shell\0".as_ptr() as *const ::core::ffi::c_char);
    } else {
        shell = options_get_string(global_s_options, b"default-shell\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if checkshell(shell) == 0 {
        shell = _PATH_BSHELL.as_ptr();
    }
    shellsize = strlen(shell) + 1;
    msg = xmalloc(cmdsize + shellsize) as *mut ::core::ffi::c_char;
    ptr::copy_nonoverlapping(cmd, msg, cmdsize);
    memcpy(
        msg.offset(cmdsize as isize) as *mut ::core::ffi::c_void,
        shell as *const ::core::ffi::c_void,
        shellsize,
    );
    proc_send((*c).peer, msgtype::MSG_EXEC, -1 as i32, msg as *const ::core::ffi::c_void, cmdsize + shellsize);
    free(msg as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn server_client_in_scrollbar_area(mut wp: *mut window_pane, mut px: i32, mut py: i32) -> i32 {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let window = &*w;
    let mut width: u32 = 0;
    let mut pad: u32 = 0;
    let mut total: u32 = 0;
    let mut start: i32 = 0;
    let mut end: i32 = 0;
    if window_pane_scrollbar_overlay(wp) == 0 {
        return 0 as i32;
    }
    if py < (*wp).yoff || py >= (*wp).yoff + (*wp).sy as i32 {
        return 0 as i32;
    }
    width = (*wp)
        .scrollbar_style
        .scrollbar_width() as u32;
    pad = (*wp)
        .scrollbar_style
        .scrollbar_pad() as u32;
    total = width + pad;
    if total == 0 as u32 || total > (*wp).sx {
        total = (*wp).sx;
    }
    if window.sb_pos == PANE_SCROLLBARS_LEFT {
        start = (*wp).xoff;
        end = (*wp).xoff + total as i32 - 1 as i32;
    } else {
        end = (*wp).xoff + (*wp).sx as i32 - 1 as i32;
        start = end - total as i32 + 1 as i32;
    }
    return (px >= start && px <= end) as i32;
}
unsafe extern "C" fn server_client_update_scrollbar_hover(
    mut c: *mut client,
    mut r#type: i32,
    mut px: i32,
    mut py: i32,
) {
    let client = &*c;
    let session = &*client.session;
    let current_winlink = &*session.current();
    let mut w: *mut window = current_winlink.window();
    let mut wp: *mut window_pane = ptr::null_mut();
    if r#type != KeyType::MouseMove as i32 {
        return;
    }
    wp = crate::mux::window::window_pane_first(w);
    while !wp.is_null() {
        if window_pane_is_visible(wp) != 0 {
            if server_client_in_scrollbar_area(wp, px, py) != 0 {
                (*wp).sb_auto_hover = 1 as i32;
                window_pane_scrollbar_show(wp, 1 as i32);
            } else {
                (*wp).sb_auto_hover = 0 as i32;
                window_pane_scrollbar_start_timer(wp);
            }
        }
        wp = crate::mux::window::window_pane_next(w, wp);
    }
}
unsafe extern "C" fn server_client_check_mouse_in_pane(
    mut wp: *mut window_pane,
    mut px: i32,
    mut py: i32,
    mut sl_mpos: *mut u32,
) -> MouseLocation {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let window = &*w;
    let mut fwp: *mut window_pane = ptr::null_mut();
    let mut pane_status: i32 = 0;
    let mut sb_w: i32 = 0;
    let mut sb_pad: i32 = 0;
    let mut pane_status_line: i32 = 0;
    let mut sl_top: i32 = 0;
    let mut sl_bottom: i32 = 0;
    let mut bdr_bottom: i32 = 0;
    let mut bdr_top: i32 = 0;
    let mut bdr_left: i32 = 0;
    let mut bdr_right: i32 = 0;
    let mut sb_start: i32 = 0;
    let mut sb_end: i32 = 0;
    let mut sb_overlay: i32 = 0;
    pane_status = window_pane_get_pane_status(wp);
    sb_overlay = window_pane_scrollbar_overlay(wp);
    if window_pane_scrollbar_visible(wp) != 0 {
        sb_w = (*wp)
            .scrollbar_style
            .scrollbar_width();
        sb_pad = (*wp)
            .scrollbar_style
            .scrollbar_pad();
        if sb_overlay != 0 && sb_w > (*wp).sx as i32 {
            sb_w = (*wp).sx as i32;
        }
    } else {
        sb_w = 0 as i32;
        sb_pad = 0 as i32;
    }
    if pane_status == PANE_STATUS_TOP {
        pane_status_line = (*wp).yoff - 1 as i32;
    } else if pane_status == PANE_STATUS_BOTTOM {
        pane_status_line = (*wp).yoff + (*wp).sy as i32;
    } else {
        pane_status_line = -1 as i32;
    }
    bdr_left = (*wp).xoff - 1 as i32;
    if sb_overlay == 0 && window.sb_pos == PANE_SCROLLBARS_LEFT {
        bdr_left -= sb_pad + sb_w;
    }
    if sb_overlay != 0
        && sb_w != 0 as i32
        && py >= (*wp).yoff
        && py < (*wp).yoff + (*wp).sy as i32
        && px >= (*wp).xoff
        && px < (*wp).xoff + (*wp).sx as i32
    {
        if (*w).sb_pos == PANE_SCROLLBARS_LEFT {
            sb_start = (*wp).xoff;
            sb_end = sb_start + sb_w - 1 as i32;
        } else {
            sb_end = (*wp).xoff + (*wp).sx as i32 - 1 as i32;
            sb_start = sb_end - sb_w + 1 as i32;
        }
        if px >= sb_start && px <= sb_end {
            sl_top = (*wp).yoff + (*wp).sb_slider_y as i32;
            sl_bottom = sl_top + (*wp).sb_slider_h as i32 - 1;
            if py < sl_top {
                return MouseLocation::ScrollbarUp;
            } else if py >= sl_top && py <= sl_bottom {
                *sl_mpos = (py - sl_top) as u32;
                return MouseLocation::ScrollbarSlider;
            } else {
                return MouseLocation::ScrollbarDown;
            }
        }
        return MouseLocation::Pane;
    }
    if (pane_status != PANE_STATUS_OFF && py != pane_status_line && py != (*wp).yoff + (*wp).sy as i32
        || (*wp).yoff == 0 as i32 && py < (*wp).sy as i32
        || py >= (*wp).yoff && py < (*wp).yoff + (*wp).sy as i32)
        && ((*w).sb_pos == PANE_SCROLLBARS_RIGHT && px < (*wp).xoff + (*wp).sx as i32 + sb_pad + sb_w
            || (*w).sb_pos == PANE_SCROLLBARS_LEFT && px < (*wp).xoff + (*wp).sx as i32 - sb_pad - sb_w)
    {
        if (*w).sb_pos == PANE_SCROLLBARS_RIGHT
            && (px >= (*wp).xoff + (*wp).sx as i32 + sb_pad && px < (*wp).xoff + (*wp).sx as i32 + sb_pad + sb_w)
            || (*w).sb_pos == PANE_SCROLLBARS_LEFT
                && (px >= (*wp).xoff - sb_pad - sb_w && px < (*wp).xoff - sb_pad)
        {
            sl_top = (*wp).yoff + (*wp).sb_slider_y as i32;
            sl_bottom = sl_top + (*wp).sb_slider_h as i32 - 1;
            if py < sl_top {
                return MouseLocation::ScrollbarUp;
            } else if py >= sl_top && py <= sl_bottom {
                *sl_mpos = (py - sl_top) as u32;
                return MouseLocation::ScrollbarSlider;
            } else {
                return MouseLocation::ScrollbarDown;
            }
        } else if window_pane_is_floating(wp) != 0
            && window_pane_get_pane_lines(wp).0 != pane_lines::PANE_LINES_NONE.0
            && (px == bdr_left || py == (*wp).yoff - 1 as i32 || py == (*wp).yoff + (*wp).sy as i32)
        {
            return MouseLocation::Border;
        } else {
            return MouseLocation::Pane;
        }
    } else {
        fwp = crate::mux::window::window_pane_first(w);
        while !fwp.is_null() {
            if window_pane_is_visible(fwp) != 0 {
                if !(window_pane_is_floating(fwp) != 0
                    && window_pane_get_pane_lines(fwp).0 == pane_lines::PANE_LINES_NONE.0)
                {
                    if window_pane_scrollbar_reserve(fwp) != 0 {
                        sb_w = (*fwp)
                            .scrollbar_style
                            .scrollbar_width();
                        sb_pad = (*fwp)
                            .scrollbar_style
                            .scrollbar_pad();
                    } else {
                        sb_w = 0 as i32;
                        sb_pad = 0 as i32;
                    }
                    bdr_top = (*fwp).yoff - 1 as i32;
                    bdr_bottom = (*fwp).yoff + (*fwp).sy as i32;
                    bdr_left = (*fwp).xoff - 1 as i32;
                    if window.sb_pos == PANE_SCROLLBARS_LEFT {
                        bdr_left -= sb_pad + sb_w;
                        bdr_right = (*fwp).xoff + (*fwp).sx as i32;
                    } else {
                        bdr_right = (*fwp).xoff + (*fwp).sx as i32 + sb_pad + sb_w;
                    }
                    if py >= (*fwp).yoff - 1 as i32 && py <= (*fwp).yoff + (*fwp).sy as i32 {
                        if px == bdr_right {
                            break;
                        }
                        if window_pane_is_floating(wp) != 0 {
                            if px == bdr_left {
                                break;
                            }
                        }
                    }
                    if px >= bdr_left && px <= (*fwp).xoff + (*fwp).sx as i32 {
                        bdr_bottom = (*fwp).yoff + (*fwp).sy as i32;
                        if py == bdr_bottom {
                            break;
                        }
                        if py == bdr_top {
                            break;
                        }
                    }
                }
            }
            fwp = crate::mux::window::window_pane_next(w, fwp);
        }
        if !fwp.is_null() {
            return MouseLocation::Border;
        }
    }
    return MouseLocation::Nowhere;
}
unsafe extern "C" fn server_client_check_mouse(mut c: *mut client, mut event: *mut key_event) -> Key {
    let mut m: *mut MouseEvent = &raw mut (*event).m;
    let client = &*c;
    let mut s: *mut session = client.session;
    let mut fs: *mut session = ptr::null_mut();
    let session = &*s;
    let current_winlink = &*session.current();
    let mut w: *mut window = current_winlink.window();
    let mut fwl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut fwp: *mut window_pane = ptr::null_mut();
    let mut lwp: *mut window_pane = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut n: u32 = 0;
    let mut sl_mpos: u32 = 0 as u32;
    let mut b: u32 = 0;
    let mut bn: u32 = 0;
    let mut ignore: i32 = 0 as i32;
    let mut modal_drag: i32 = 0 as i32;
    let mut key = Key::default();
    let (core, client_key) = server_client_core(c);
    let deadline_owner = DeadlineOwner::Client(client_key);
    let mut sr: *mut style_range = ptr::null_mut();
    let mut r#type: KeyType = KeyType::NoType;
    let mut loc: MouseLocation = MouseLocation::Nowhere;
    log_debug(
        b"%s mouse %02x at %u,%u (last %u,%u) (%d)\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*m).button,
        (*m).x,
        (*m).y,
        (*m).last_x,
        (*m).last_y,
        (*c).tty
            .mouse_drag_flag,
    );
    if (*c)
        .tty
        .mouse_last_pane
        != -1 as i32
    {
        lwp = window_pane_find_by_id(PaneId::new(
            (*c).tty
                .mouse_last_pane as u32,
        ));
        if !lwp.is_null() {
            log_debug(
                b"%s mouse last pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
                (*lwp)
                    .id
                    .get(),
            );
        }
    }
    '_have_event: {
        if (*event).key == Key::DOUBLECLICK {
            r#type = KeyType::DoubleClick;
            x = (*m).x;
            y = (*m).y;
            b = (*m).button;
            ignore = 1 as i32;
            log_debug(b"double-click at %u,%u\0".as_ptr() as *const ::core::ffi::c_char, x, y);
        } else if (*m).sgr_type != ' ' as u32
            && (*m).sgr_button & MOUSE_MASK_DRAG as u32 != 0
            && (*m).sgr_button & MOUSE_MASK_BUTTONS as u32 == 3 as u32
            || (*m).sgr_type == ' ' as u32
                && (*m).button & MOUSE_MASK_DRAG as u32 != 0
                && (*m).button & MOUSE_MASK_BUTTONS as u32 == 3 as u32
                && (*m).last_button & MOUSE_MASK_BUTTONS as u32 == 3 as u32
        {
            r#type = KeyType::MouseMove;
            x = (*m).x;
            y = (*m).y;
            b = 0 as u32;
            log_debug(b"move at %u,%u\0".as_ptr() as *const ::core::ffi::c_char, x, y);
        } else if (*m).button & MOUSE_MASK_DRAG as u32 != 0 {
            r#type = KeyType::MouseDrag;
            if (*c)
                .tty
                .mouse_drag_flag
                != 0
            {
                x = (*m).x;
                y = (*m).y;
                b = (*m).button;
                if x == (*m).last_x && y == (*m).last_y {
                    return Key::UNKNOWN;
                }
                log_debug(b"drag update at %u,%u\0".as_ptr() as *const ::core::ffi::c_char, x, y);
            } else {
                x = (*m).last_x;
                y = (*m).last_y;
                b = (*m).last_button;
                log_debug(b"drag start at %u,%u\0".as_ptr() as *const ::core::ffi::c_char, x, y);
            }
        } else if (*m).button & MOUSE_MASK_BUTTONS as u32 == MOUSE_WHEEL_UP as u32
            || (*m).button & MOUSE_MASK_BUTTONS as u32 == MOUSE_WHEEL_DOWN as u32
        {
            if (*m).button & MOUSE_MASK_BUTTONS as u32 == MOUSE_WHEEL_UP as u32 {
                r#type = KeyType::WheelUp;
            } else {
                r#type = KeyType::WheelDown;
            }
            x = (*m).x;
            y = (*m).y;
            b = (*m).button;
            log_debug(b"wheel at %u,%u\0".as_ptr() as *const ::core::ffi::c_char, x, y);
        } else if (*m).button & MOUSE_MASK_BUTTONS as u32 == 3 as u32 {
            r#type = KeyType::MouseUp;
            x = (*m).x;
            y = (*m).y;
            b = (*m).last_button;
            if (*m).sgr_type == 'm' as u32 {
                b = (*m).sgr_button;
            }
            log_debug(b"up at %u,%u\0".as_ptr() as *const ::core::ffi::c_char, x, y);
        } else {
            if (*c).flags & CLIENT_DOUBLECLICK as u64 != 0 {
                core.disarm(deadline_owner, DeadlineKind::ClientClick);
                (*c).flags &= !CLIENT_DOUBLECLICK as u64;
                r#type = KeyType::SecondClick;
                x = (*m).x;
                y = (*m).y;
                b = (*m).button;
                log_debug(b"second-click at %u,%u\0".as_ptr() as *const ::core::ffi::c_char, x, y);
                (*c).flags |= CLIENT_TRIPLECLICK as u64;
            } else if (*c).flags & CLIENT_TRIPLECLICK as u64 != 0 {
                core.disarm(deadline_owner, DeadlineKind::ClientClick);
                (*c).flags &= !CLIENT_TRIPLECLICK as u64;
                r#type = KeyType::TripleClick;
                x = (*m).x;
                y = (*m).y;
                b = (*m).button;
                log_debug(b"triple-click at %u,%u\0".as_ptr() as *const ::core::ffi::c_char, x, y);
                break '_have_event;
            }
            if r#type == KeyType::NoType {
                r#type = KeyType::MouseDown;
                x = (*m).x;
                y = (*m).y;
                b = (*m).button;
                log_debug(b"down at %u,%u\0".as_ptr() as *const ::core::ffi::c_char, x, y);
                (*c).flags |= CLIENT_DOUBLECLICK as u64;
            }
        }
    }
    if r#type == KeyType::NoType {
        return Key::UNKNOWN;
    }
    (*m).session_id = (*s)
        .id
        .get() as i32;
    (*m).window_id = -1 as i32;
    (*m).pane_id = -1 as i32;
    (*m).ignore = ignore != 0;
    (*m).status_at = status_at_line(c);
    (*m).status_lines = status_line_size(c);
    if (*m).status_at != -1 as i32
        && y >= (*m).status_at as u32
        // A terminal reply can make the status start wrap past the tty height.
        && y < ((*m).status_at as u32).wrapping_add((*m).status_lines)
    {
        sr = status_get_range(c, x, y - (*m).status_at as u32);
        if sr.is_null() {
            loc = MouseLocation::StatusDefault;
        } else {
            match (*sr).r#type {
                RangeType::None => {
                    return Key::UNKNOWN;
                }
                RangeType::Left => {
                    log_debug(b"mouse range: left\0".as_ptr() as *const ::core::ffi::c_char);
                    loc = MouseLocation::StatusLeft;
                }
                RangeType::Right => {
                    log_debug(b"mouse range: right\0".as_ptr() as *const ::core::ffi::c_char);
                    loc = MouseLocation::StatusRight;
                }
                RangeType::Pane => {
                    fwp = window_pane_find_by_id(PaneId::new((*sr).argument));
                    if fwp.is_null() {
                        return Key::UNKNOWN;
                    }
                    (*m).pane_id = (*sr).argument as i32;
                    log_debug(b"mouse range: pane %%%u\0".as_ptr() as *const ::core::ffi::c_char, (*m).pane_id);
                    loc = MouseLocation::Status;
                }
                RangeType::Window => {
                    fwl = winlink_find_by_index(&raw mut (*s).windows, (*sr).argument as i32);
                    if fwl.is_null() {
                        return Key::UNKNOWN;
                    }
                    let winlink = &*fwl;
                    let window = &*winlink.window();
                    (*m).window_id = window
                        .id
                        .get() as i32;
                    log_debug(
                        b"mouse range: window @%u\0".as_ptr() as *const ::core::ffi::c_char,
                        (*m).window_id,
                    );
                    loc = MouseLocation::Status;
                }
                RangeType::Session => {
                    fs = session_find_by_id(SessionId::new((*sr).argument));
                    if fs.is_null() {
                        return Key::UNKNOWN;
                    }
                    (*m).session_id = (*sr).argument as i32;
                    log_debug(
                        b"mouse range: session $%u\0".as_ptr() as *const ::core::ffi::c_char,
                        (*m).session_id,
                    );
                    loc = MouseLocation::Status;
                }
                RangeType::User => {
                    log_debug(b"mouse range: user\0".as_ptr() as *const ::core::ffi::c_char);
                    loc = MouseLocation::Status;
                }
                RangeType::Control => {
                    n = (*sr).argument;
                    log_debug(b"mouse range: control %u\0".as_ptr() as *const ::core::ffi::c_char, n);
                    loc = MouseLocation::try_from((MouseLocation::Control0 as u32) + n)
                        .expect("control ranges are 0-9");
                }
            }
        }
    }
    if loc == MouseLocation::Nowhere
        && (*c)
            .tty
            .mouse_scrolling
    {
        if !lwp.is_null() {
            loc = MouseLocation::ScrollbarSlider;
            let pane = &*lwp;
            let window = &*pane.window();
            (*m).pane_id = pane
                .id
                .get() as i32;
            (*m).window_id = window
                .id
                .get() as i32;
        }
    } else if loc == MouseLocation::Nowhere {
        px = x;
        if (*m).status_at == 0 as i32 && y >= (*m).status_lines {
            py = y - (*m).status_lines;
        } else if (*m).status_at > 0 as i32 && y >= (*m).status_at as u32 {
            py = ((*m).status_at - 1 as i32) as u32;
        } else {
            py = y;
        }
        tty_window_offset(
            &raw mut (*c).tty,
            &raw mut (*m).offset_x,
            &raw mut (*m).offset_y,
            &raw mut sx,
            &raw mut sy,
        );
        log_debug(
            b"mouse window @%u at %u,%u (%ux%u)\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id
                .get(),
            (*m).offset_x,
            (*m).offset_y,
            sx,
            sy,
        );
        if px > sx || py > sy {
            server_client_update_scrollbar_hover(c, r#type as i32, -1 as i32, -1 as i32);
            return Key::UNKNOWN;
        }
        // Terminal mouse coordinates can reach u32::MAX before viewport translation.
        px = px.wrapping_add((*m).offset_x);
        py = py.wrapping_add((*m).offset_y);
        let modal_pointer = {
            let window = &*w;
            window.modal()
        };
        if !modal_pointer.is_null() && window_pane_contains(modal_pointer, px, py) == 0 {
            if lwp == modal_pointer
                && (*c)
                    .tty
                    .mouse_drag_flag
                    != 0 as i32
                && (r#type == KeyType::MouseDrag || r#type == KeyType::MouseUp)
            {
                modal_drag = 1 as i32;
                wp = lwp;
                loc = MouseLocation::Pane;
                (*m).pane_id = (*wp)
                    .id
                    .get() as i32;
                let pane = &*wp;
                let window = &*pane.window();
                (*m).window_id = window
                    .id
                    .get() as i32;
            } else {
                server_client_update_scrollbar_hover(c, r#type as i32, -1 as i32, -1 as i32);
                (*c).tty
                    .mouse_drag_update = None;
                (*c).tty
                    .mouse_drag_release = None;
                (*c).tty
                    .mouse_drag_flag = 0 as i32;
                (*c).tty
                    .mouse_scrolling = false;
                (*c).tty
                    .mouse_slider_mpos = -1 as i32;
                (*c).tty
                    .mouse_last_pane = -1 as i32;
                let modal_pane = &*modal_pointer;
                if modal_pane
                    .flags
                    .contains(PaneFlags::CLOSEONCLICK)
                    && (r#type == KeyType::MouseDown
                        || r#type == KeyType::SecondClick
                        || r#type == KeyType::TripleClick)
                {
                    server_kill_pane(modal_pointer);
                }
                return Key::UNKNOWN;
            }
        }
        server_client_update_scrollbar_hover(c, r#type as i32, px as i32, py as i32);
        if modal_drag == 0 {
            if r#type == KeyType::MouseDrag && !lwp.is_null() {
                wp = lwp;
            } else {
                wp = window_get_active_at(w, px, py);
            }
        }
        if wp.is_null() {
            loc = MouseLocation::Empty;
            (*m).window_id = (*w)
                .id
                .get() as i32;
            log_debug(b"mouse %u,%u on empty area\0".as_ptr() as *const ::core::ffi::c_char, x, y);
        } else {
            if modal_drag == 0 {
                loc = server_client_check_mouse_in_pane(wp, px as i32, py as i32, &raw mut sl_mpos);
            }
            if loc == MouseLocation::Pane {
                log_debug(
                    b"mouse %u,%u on pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
                    x,
                    y,
                    (*wp)
                        .id
                        .get(),
                );
            } else if loc == MouseLocation::Border {
                sr = window_pane_status_get_range(wp, px, py);
                if !sr.is_null() {
                    n = (*sr).argument;
                    loc = MouseLocation::try_from((MouseLocation::Control0 as u32) + n)
                        .expect("control ranges are 0-9");
                }
                log_debug(
                    b"mouse on pane %%%u border\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp)
                        .id
                        .get(),
                );
            } else if loc == MouseLocation::ScrollbarUp
                || loc == MouseLocation::ScrollbarSlider
                || loc == MouseLocation::ScrollbarDown
            {
                log_debug(
                    b"mouse on pane %%%u scrollbar\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp)
                        .id
                        .get(),
                );
            }
            let pane = &*wp;
            let window = &*pane.window();
            (*m).pane_id = pane
                .id
                .get() as i32;
            (*m).window_id = window
                .id
                .get() as i32;
        }
    } else {
        server_client_update_scrollbar_hover(c, r#type as i32, -1 as i32, -1 as i32);
    }
    if r#type == KeyType::MouseDown || r#type == KeyType::SecondClick || r#type == KeyType::TripleClick {
        if r#type != KeyType::MouseDown
            && ((*m).button != (*c).click_button
                || loc as i32 != (*c).click_loc
                || (*m).pane_id != (*c).click_wp)
        {
            r#type = KeyType::MouseDown;
            log_debug(b"click sequence reset at %u,%u\0".as_ptr() as *const ::core::ffi::c_char, x, y);
            (*c).flags &= !CLIENT_TRIPLECLICK as u64;
            (*c).flags |= CLIENT_DOUBLECLICK as u64;
        }
        if r#type != KeyType::TripleClick && KEYC_CLICK_TIMEOUT != 0 as i32 {
            (*c).click_event = *m;
            (*c).click_button = (*m).button;
            (*c).click_loc = loc as i32;
            (*c).click_wp = (*m).pane_id;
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
    key = Key::UNKNOWN;
    if r#type != KeyType::MouseDrag
        && r#type != KeyType::WheelUp
        && r#type != KeyType::WheelDown
        && r#type != KeyType::DoubleClick
        && r#type != KeyType::TripleClick
        && (*c)
            .tty
            .mouse_drag_flag
            != 0 as i32
    {
        if (*c)
            .tty
            .mouse_drag_release
            .is_some()
        {
            (*c).tty
                .mouse_drag_release
                .expect("non-null function pointer")(c, m);
        }
        (*c).tty
            .mouse_drag_update = None;
        (*c).tty
            .mouse_drag_release = None;
        (*c).tty
            .mouse_scrolling = false;
        r#type = KeyType::MouseDragEnd;
        (*c).tty
            .mouse_drag_flag = 0 as i32;
        (*c).tty
            .mouse_slider_mpos = -1 as i32;
        (*c).tty
            .mouse_last_pane = -1 as i32;
    }
    if r#type == KeyType::MouseMove && loc == MouseLocation::Pane {
        key = Key::MOUSEMOVE_PANE;
        let active_pointer = {
            let window = &*w;
            window.active()
        };
        if !wp.is_null()
            && wp != active_pointer
            && options_get_number((*s).options, b"focus-follows-mouse\0".as_ptr() as *const ::core::ffi::c_char)
                != 0
        {
            window_redraw_active_switch(w, wp);
            window_set_active_pane(w, wp, 1 as i32);
            server_redraw_window_borders(w);
            server_status_window(w);
        }
    }
    if r#type == KeyType::MouseDrag {
        if (*c)
            .tty
            .mouse_drag_update
            .is_some()
        {
            key = Key::DRAGGING;
        }
        if (*c)
            .tty
            .mouse_drag_flag
            == 0 as i32
        {
            (*c).tty
                .mouse_drag_x = px;
            (*c).tty
                .mouse_drag_y = py;
        }
        (*c).tty
            .mouse_drag_flag = ((b & MOUSE_MASK_BUTTONS as u32) + 1) as i32;
        if lwp.is_null() {
            wp = window_get_active_at(w, px, py);
            lwp = wp;
            if !wp.is_null() {
                (*c).tty
                    .mouse_last_pane = (*wp)
                    .id
                    .get() as i32;
            }
        }
        if !(*c)
            .tty
            .mouse_scrolling
            && loc == MouseLocation::ScrollbarSlider
        {
            (*c).tty
                .mouse_scrolling = true;
            if (*m).status_at == 0 as i32 {
                (*c).tty
                    .mouse_slider_mpos = (sl_mpos + (*m).status_lines) as i32;
            } else {
                (*c).tty
                    .mouse_slider_mpos = sl_mpos as i32;
            }
        }
    }
    if key == Key::UNKNOWN {
        if b & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_1 as u32 {
            bn = 1 as u32;
        } else if b & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_2 as u32 {
            bn = 2 as u32;
        } else if b & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_3 as u32 {
            bn = 3 as u32;
        } else if b & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_6 as u32 {
            bn = 6 as u32;
        } else if b & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_7 as u32 {
            bn = 7 as u32;
        } else if b & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_8 as u32 {
            bn = 8 as u32;
        } else if b & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_9 as u32 {
            bn = 9 as u32;
        } else if b & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_10 as u32 {
            bn = 10 as u32;
        } else if b & MOUSE_MASK_BUTTONS as u32 == MOUSE_BUTTON_11 as u32 {
            bn = 11 as u32;
        } else {
            bn = 0 as u32;
        }
        key = Key::from(
            (r#type as u64) << 32 as i32
                | (bn as u64) << KEYC_MOUSE_BUTTON_SHIFT
                | (loc as u64) << KEYC_MOUSE_LOCATION_SHIFT,
        );
    }
    if b & MOUSE_MASK_META as u32 != 0 {
        key |= KeyModifiers::META;
    }
    if b & MOUSE_MASK_CTRL as u32 != 0 {
        key |= KeyModifiers::CTRL;
    }
    if b & MOUSE_MASK_SHIFT as u32 != 0 {
        key |= KeyModifiers::SHIFT;
    }
    if log_get_level() != 0 as i32 {
        log_debug(
            b"mouse key is %s\0".as_ptr() as *const ::core::ffi::c_char,
            key_to_cstring(key, true).as_ptr(),
        );
    }
    return key;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_update_theme_colours(mut c: *mut client) {
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut value: *const ::core::ffi::c_char = ptr::null();
    let mut theme: client_theme = client_theme::THEME_UNKNOWN;
    let mut expanded: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut option: i32 = 0;
    if c.is_null() {
        return;
    }
    option = options_get_number(global_options, b"theme\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    if option == 1 as i32 {
        for theme_colour in ThemeColour::ALL {
            (*c).theme_colours[theme_colour.index()] = Colour::Basic(theme_colour.terminal_colour());
        }
        return;
    }
    ft = format_create_no_jobs(c, ptr::null_mut(), FORMAT_NONE, FORMAT_NOJOBS);
    format_defaults(ft, c, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    theme = (*c).theme;
    if theme.0 == client_theme::THEME_UNKNOWN.0 {
        theme = (*c)
            .tty
            .bg
            .map_or(client_theme::THEME_UNKNOWN, Colour::background_theme);
    }
    if option == 2 as i32 {
        theme = client_theme::THEME_LIGHT;
    } else if option == 3 as i32 {
        theme = client_theme::THEME_DARK;
    }
    for theme_colour in ThemeColour::ALL {
        (*c).theme_colours[theme_colour.index()] = Colour::Default;
        value = options_get_string(
            global_options,
            theme_colour
                .option_name(theme)
                .as_ptr(),
        );
        expanded = format_expand(ft, value);
        let colour = Colour::try_from(::core::ffi::CStr::from_ptr(expanded).to_bytes());
        free(expanded as *mut ::core::ffi::c_void);
        // A theme colour cannot be defined as another theme colour.
        if let Ok(colour) = colour
            && !matches!(colour, Colour::Theme(_))
        {
            (*c).theme_colours[theme_colour.index()] = colour;
        }
    }
    format_free(ft);
}
unsafe extern "C" fn server_client_is_bracket_paste(mut c: *mut client, mut key: Key) -> i32 {
    if key.base() == Key::PASTE_START {
        (*c).flags = ((*c).flags as u64 | CLIENT_BRACKETPASTING) as u64;
        (*c).paste_time = current_time;
        log_debug(b"%s: bracket paste on\0".as_ptr() as *const ::core::ffi::c_char, (*c).name);
        return 0 as i32;
    }
    if key.base() == Key::PASTE_END {
        (*c).flags = ((*c).flags as u64 & !CLIENT_BRACKETPASTING) as u64;
        log_debug(b"%s: bracket paste off\0".as_ptr() as *const ::core::ffi::c_char, (*c).name);
        return 0 as i32;
    }
    return ((*c).flags as u64 & CLIENT_BRACKETPASTING != 0) as i32;
}
unsafe extern "C" fn server_client_is_assume_paste(mut c: *mut client) -> i32 {
    let mut s: *mut session = (*c).session;
    let mut tv: timeval = timeval {
        tv_sec: 0,
        tv_usec: 0,
    };
    let mut t: i32 = 0;
    if (*c).flags as u64 & CLIENT_BRACKETPASTING != 0 {
        return 0 as i32;
    }
    t = options_get_number((*s).options, b"assume-paste-time\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    if t == 0 as i32 {
        return 0 as i32;
    }
    if tty_term_has(
        (*c).tty
            .term,
        tty_code_code::TTYC_ENBP,
    ) != 0
    {
        return 0 as i32;
    }
    tv.tv_sec = (*c)
        .activity_time
        .tv_sec
        - (*c)
            .last_activity_time
            .tv_sec;
    tv.tv_usec = (*c)
        .activity_time
        .tv_usec
        - (*c)
            .last_activity_time
            .tv_usec;
    if tv.tv_usec < 0 as __suseconds_t {
        tv.tv_sec -= 1;
        tv.tv_usec += 1000000 as __suseconds_t;
    }
    if tv.tv_sec == 0 as __time_t && tv.tv_usec < (t * 1000 as i32) as __suseconds_t {
        if (*c).flags as u64 & CLIENT_ASSUMEPASTING != 0 {
            return 1 as i32;
        }
        (*c).flags = ((*c).flags as u64 | CLIENT_ASSUMEPASTING) as u64;
        (*c).paste_time = current_time;
        log_debug(b"%s: assume paste on\0".as_ptr() as *const ::core::ffi::c_char, (*c).name);
        return 0 as i32;
    }
    if (*c).flags as u64 & CLIENT_ASSUMEPASTING != 0 {
        (*c).flags = ((*c).flags as u64 & !CLIENT_ASSUMEPASTING) as u64;
        log_debug(b"%s: assume paste off\0".as_ptr() as *const ::core::ffi::c_char, (*c).name);
    }
    return 0 as i32;
}
unsafe extern "C" fn server_client_update_latest(mut c: *mut client) {
    let mut w: *mut window = ptr::null_mut();
    let client = &*c;
    if client
        .session
        .is_null()
    {
        return;
    }
    let session = &*client.session;
    let current_winlink = &*session.current();
    w = current_winlink.window();
    let window = &mut *w;
    if window.latest == c as *mut ::core::ffi::c_void {
        return;
    }
    window.latest = c as *mut ::core::ffi::c_void;
    if options_get_number(window.options, b"window-size\0".as_ptr() as *const ::core::ffi::c_char)
        == WINDOW_SIZE_LATEST as i64
    {
        recalculate_size(w, 0 as i32);
    }
    events_fire_client(b"client-active\0".as_ptr() as *const ::core::ffi::c_char, c);
}
unsafe extern "C" fn server_client_repeat_time(mut c: *mut client, mut bd: *mut KeyBinding) -> u32 {
    let mut s: *mut session = (*c).session;
    let mut repeat: u32 = 0;
    let mut initial: u32 = 0;
    if !(*bd).repeat() {
        return 0 as u32;
    }
    repeat = options_get_number((*s).options, b"repeat-time\0".as_ptr() as *const ::core::ffi::c_char) as u32;
    if repeat == 0 as u32 {
        return 0 as u32;
    }
    if !(*c).flags & CLIENT_REPEAT as u64 != 0 || (*bd).key() != (*c).last_key {
        initial =
            options_get_number((*s).options, b"initial-repeat-time\0".as_ptr() as *const ::core::ffi::c_char)
                as u32;
        if initial != 0 as u32 {
            repeat = initial;
        }
    }
    return repeat;
}
unsafe extern "C" fn server_client_handle_dead_key(mut wp: *mut window_pane, mut key: Key) -> i32 {
    let mut remain_on_exit: i32 = 0;
    if wp.is_null()
        || !(*wp)
            .flags
            .contains(PaneFlags::EXITED)
        || key.is_mouse()
        || key.is_paste()
    {
        return 0 as i32;
    }
    remain_on_exit =
        options_get_number((*wp).options, b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    if remain_on_exit != 3 as i32 && remain_on_exit != 4 as i32 {
        return 0 as i32;
    }
    options_set_number((*wp).options, b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char, 0 as i64);
    server_destroy_pane(wp, 0 as i32);
    return 1 as i32;
}
unsafe fn server_client_key_callback(
    mut item: *mut cmdq_item,
    event: *mut key_event,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut c: *mut client = ptr::null_mut();
    let mut ec: *mut client = (*event).client;
    let mut key: Key = (*event).key;
    let mut m: *mut MouseEvent = &raw mut (*event).m;
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let mut table: *mut KeyTable = ptr::null_mut();
    let mut first: *mut KeyTable = ptr::null_mut();
    let mut bd: *mut KeyBinding = ptr::null_mut();
    let mut repeat: u32 = 0;
    let mut flags: u64 = 0;
    let mut prefix_delay: u64 = 0;
    let mut target = cmd_find_state::default();
    let mut key0 = Key::default();
    let mut prefix = Key::default();
    let mut prefix2 = Key::default();
    if !ec.is_null() {
        c = ec;
    } else {
        c = cmdq_get_client(item);
    }
    s = (*c).session;
    '_out: {
        if !(s.is_null() || (*c).flags & CLIENT_UNATTACHEDFLAGS as u64 != 0) {
            let session = &*s;
            wl = session.current();
            memcpy(
                &raw mut (*c).last_activity_time as *mut ::core::ffi::c_void,
                &raw mut (*c).activity_time as *const ::core::ffi::c_void,
                size_of::<timeval>(),
            );
            if gettimeofday(&raw mut (*c).activity_time, NULL) != 0 as i32 {
                fatal(b"gettimeofday failed\0".as_ptr() as *const ::core::ffi::c_char);
            }
            session_update_activity(s, &raw mut (*c).activity_time);
            (*m).valid = false;
            if key == Key::MOUSE || key == Key::DOUBLECLICK {
                if (*c).flags & CLIENT_READONLY as u64 != 0 {
                    break '_out;
                } else {
                    key = server_client_check_mouse(c, event);
                    if key == Key::UNKNOWN {
                        break '_out;
                    } else {
                        (*m).valid = true;
                        (*m).key = key;
                        if key.base() == Key::DRAGGING {
                            (*c).tty
                                .mouse_drag_update
                                .expect("non-null function pointer")(c, m);
                            break '_out;
                        } else {
                            (*event).key = key;
                        }
                    }
                }
            }
            if !key.is_mouse() || cmd_find_from_mouse(&mut target, m, FindFlags::empty()) != 0 as i32 {
                cmd_find_from_client(&mut target, c, FindFlags::empty());
            }
            wp = target.pane();
            '_forward_key: {
                if !(key.is_mouse()
                    && options_get_number((*s).options, b"mouse\0".as_ptr() as *const ::core::ffi::c_char) == 0)
                {
                    if server_client_is_bracket_paste(c, key) == 0 {
                        if !(!key.is_mouse()
                            && key != Key::FOCUS_IN
                            && key != Key::FOCUS_OUT
                            && !key.has(KeyModifiers::SENT)
                            && server_client_is_assume_paste(c) != 0)
                        {
                            if !wp.is_null()
                                && (*wp)
                                    .flags
                                    .contains(PaneFlags::CAPTUREALLKEYS)
                                && !(*wp)
                                    .flags
                                    .contains(PaneFlags::EXITED)
                                && !key.is_mouse()
                                && (*wp)
                                    .modes
                                    .is_empty()
                            {
                                break '_forward_key;
                            } else if key == Key::FOCUS_IN || key == Key::FOCUS_OUT {
                                break '_forward_key;
                            } else {
                                if server_client_is_default_key_table(c, (*c).keytable) != 0
                                    && !wp.is_null()
                                    && {
                                        wme = (*wp).current_mode();
                                        !wme.is_null()
                                    }
                                {
                                    if let Some(name) =
                                        crate::mux::window::window_mode_call(wme, |mode| mode.key_table(wme))
                                    {
                                        table = key_bindings_get_table(name.as_ptr(), true);
                                    } else {
                                        table = (*c).keytable;
                                    }
                                } else {
                                    table = (*c).keytable;
                                }
                                first = table;
                                loop {
                                    prefix = Key::from(options_get_number(
                                        (*s).options,
                                        b"prefix\0".as_ptr() as *const ::core::ffi::c_char,
                                    ) as u64);
                                    prefix2 = Key::from(options_get_number(
                                        (*s).options,
                                        b"prefix2\0".as_ptr() as *const ::core::ffi::c_char,
                                    ) as u64);
                                    key0 = key.base_with_modifiers();
                                    if (key0 == prefix.base_with_modifiers()
                                        || key0 == prefix2.base_with_modifiers())
                                        && strcmp(
                                            (*table)
                                                .name()
                                                .as_ptr(),
                                            b"prefix\0".as_ptr() as *const ::core::ffi::c_char,
                                        ) != 0 as i32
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
                                                    (*table)
                                                        .name()
                                                        .as_ptr(),
                                                );
                                            } else {
                                                log_debug(
                                                    b"key table %s (pane %%%u)\0".as_ptr()
                                                        as *const ::core::ffi::c_char,
                                                    (*table)
                                                        .name()
                                                        .as_ptr(),
                                                    (*wp)
                                                        .id
                                                        .get(),
                                                );
                                            }
                                            if (*c).flags & CLIENT_REPEAT as u64 != 0 {
                                                log_debug(b"currently repeating\0".as_ptr()
                                                    as *const ::core::ffi::c_char);
                                            }
                                            bd = key_bindings_get(table, key0);
                                            prefix_delay = options_get_number(
                                                global_options,
                                                b"prefix-timeout\0".as_ptr() as *const ::core::ffi::c_char,
                                            ) as u64;
                                            if prefix_delay > 0 as u64
                                                && strcmp(
                                                    (*table)
                                                        .name()
                                                        .as_ptr(),
                                                    b"prefix\0".as_ptr() as *const ::core::ffi::c_char,
                                                ) == 0 as i32
                                                && server_client_key_table_activity_diff(c) > prefix_delay
                                            {
                                                if !bd.is_null()
                                                    && (*c).flags & CLIENT_REPEAT as u64 != 0
                                                    && (*bd).repeat()
                                                {
                                                    log_debug(
                                                        b"prefix timeout ignored, repeat is active\0".as_ptr()
                                                            as *const ::core::ffi::c_char,
                                                    );
                                                } else {
                                                    log_debug(b"prefix timeout exceeded\0".as_ptr()
                                                        as *const ::core::ffi::c_char);
                                                    server_client_set_key_table(c, ptr::null());
                                                    table = (*c).keytable;
                                                    first = table;
                                                    server_status_client(c);
                                                    break;
                                                }
                                            }
                                            if !bd.is_null() {
                                                if (*c).flags & CLIENT_REPEAT as u64 != 0 && !(*bd).repeat() {
                                                    log_debug(
                                                        b"found in key table %s (not repeating)\0".as_ptr()
                                                            as *const ::core::ffi::c_char,
                                                        (*table)
                                                            .name()
                                                            .as_ptr(),
                                                    );
                                                    server_client_set_key_table(c, ptr::null());
                                                    table = (*c).keytable;
                                                    first = table;
                                                    (*c).flags &= !CLIENT_REPEAT as u64;
                                                    server_status_client(c);
                                                    break;
                                                } else {
                                                    log_debug(
                                                        b"found in key table %s\0".as_ptr()
                                                            as *const ::core::ffi::c_char,
                                                        (*table)
                                                            .name()
                                                            .as_ptr(),
                                                    );
                                                    (*table).add_reference();
                                                    repeat = server_client_repeat_time(c, bd);
                                                    if repeat != 0 as u32 {
                                                        (*c).flags |= CLIENT_REPEAT as u64;
                                                        (*c).last_key = (*bd).key();
                                                        let (core, key) = server_client_core(c);
                                                        core.try_arm(
                                                            DeadlineOwner::Client(key),
                                                            DeadlineKind::ClientKeyRepeat,
                                                            (*c).repeat_deadline_order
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
                                                        (*c).flags &= !CLIENT_REPEAT as u64;
                                                        server_client_set_key_table(c, ptr::null());
                                                    }
                                                    server_status_client(c);
                                                    key_bindings_dispatch(bd, item, c, event, &raw mut target);
                                                    key_bindings_unref_table(table);
                                                    break '_out;
                                                }
                                            } else if key0 != Key::ANY {
                                                key0 = Key::ANY;
                                            } else {
                                                if key == Key::MOUSEMOVE_PANE
                                                    || key == Key::MOUSEMOVE_STATUS
                                                    || key == Key::MOUSEMOVE_STATUS_LEFT
                                                    || key == Key::MOUSEMOVE_STATUS_RIGHT
                                                    || key == Key::MOUSEMOVE_STATUS_DEFAULT
                                                    || key == Key::MOUSEMOVE_BORDER
                                                {
                                                    break '_forward_key;
                                                }
                                                log_debug(
                                                    b"not found in key table %s\0".as_ptr()
                                                        as *const ::core::ffi::c_char,
                                                    (*table)
                                                        .name()
                                                        .as_ptr(),
                                                );
                                                if server_client_is_default_key_table(c, table) == 0
                                                    || (*c).flags & CLIENT_REPEAT as u64 != 0
                                                {
                                                    log_debug(b"trying in root table\0".as_ptr()
                                                        as *const ::core::ffi::c_char);
                                                    server_client_set_key_table(c, ptr::null());
                                                    table = (*c).keytable;
                                                    if (*c).flags & CLIENT_REPEAT as u64 != 0 {
                                                        first = table;
                                                    }
                                                    (*c).flags &= !CLIENT_REPEAT as u64;
                                                    server_status_client(c);
                                                    break;
                                                } else {
                                                    if !(first != table && !flags & CLIENT_REPEAT as u64 != 0) {
                                                        break '_forward_key;
                                                    }
                                                    server_client_set_key_table(c, ptr::null());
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
                    if (*c).flags & CLIENT_READONLY as u64 != 0 {
                        break '_out;
                    } else {
                        if !(*event)
                            .buf
                            .is_null()
                        {
                            window_pane_paste(wp, key, (*event).buf, (*event).len);
                        }
                        key = Key::NONE;
                        break '_out;
                    }
                }
            }
            if server_client_handle_dead_key(wp, key) == 0 {
                if (*c).flags & CLIENT_READONLY as u64 == 0 {
                    if !wp.is_null() {
                        window_pane_key(wp, c, s, wl, key, m);
                    }
                }
            }
        }
    }
    if !s.is_null() && key != Key::FOCUS_OUT {
        server_client_update_latest(c);
    }
    if !ec.is_null() {
        server_client_unref(ec);
    }
    free((*event).buf as *mut ::core::ffi::c_void);
    free(event as *mut ::core::ffi::c_void);
    return Ok(CmdFlow::Normal);
}
unsafe extern "C" fn server_client_handle_menu_key(mut c: *mut client, mut event: *mut key_event) -> i32 {
    let client = &*c;
    let session = &*client.session;
    let current_winlink = &*session.current();
    let mut w: *mut window = current_winlink.window();
    let mut new_event: key_event = key_event {
        client: ptr::null_mut(),
        key: Key::default(),
        m: MouseEvent::default(),
        buf: ptr::null_mut(),
        len: 0,
    };
    let mut m: *mut MouseEvent = ptr::null_mut();
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if (*w)
        .menu
        .is_null()
    {
        return 0 as i32;
    }
    memcpy(
        &raw mut new_event as *mut ::core::ffi::c_void,
        event as *const ::core::ffi::c_void,
        size_of::<key_event>(),
    );
    if (*event)
        .key
        .is_mouse()
    {
        m = &raw mut new_event.m;
        (*m).status_at = status_at_line(c);
        (*m).status_lines = status_line_size(c);
        tty_window_offset(&raw mut (*c).tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
        // A terminal mouse report can reach u32::MAX before viewport translation.
        (*m).x = (*m)
            .x
            .wrapping_add(ox);
        if (*m).status_at == 0 as i32 {
            if (*m).y < (*m).status_lines {
                (*m).y = UINT_MAX as u32;
                (*m).x = (*m).y;
            } else {
                (*m).y = ((*m).y - (*m).status_lines).wrapping_add(oy);
            }
        } else if (*m).status_at > 0 as i32 && (*m).y >= (*m).status_at as u32 {
            (*m).y = UINT_MAX as u32;
            (*m).x = (*m).y;
        } else {
            (*m).y = (*m)
                .y
                .wrapping_add(oy);
        }
    }
    if menu_key(c, (*w).menu, &raw mut new_event) == 1 as i32 {
        menu_close(w);
    }
    return 1 as i32;
}
unsafe extern "C" fn server_client_handle_key0(
    mut c: *mut client,
    mut event: *mut key_event,
    mut after: *mut cmdq_item,
    mut next: *mut *mut cmdq_item,
) -> i32 {
    let mut s: *mut session = (*c).session;
    let mut item: *mut cmdq_item = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    if s.is_null() || (*c).flags & CLIENT_UNATTACHEDFLAGS as u64 != 0 {
        return 0 as i32;
    }
    if (*event).key == Key::REPORT_LIGHT_THEME {
        server_client_report_theme(c, client_theme::THEME_LIGHT);
        return 0 as i32;
    }
    if (*event).key == Key::REPORT_DARK_THEME {
        server_client_report_theme(c, client_theme::THEME_DARK);
        return 0 as i32;
    }
    if !(*c).flags & CLIENT_READONLY as u64 != 0 {
        if (*c)
            .message_string
            .is_some()
        {
            if (*c).message_ignore_keys != 0 {
                return 0 as i32;
            }
            status_message_clear(c);
        }
        if (*c)
            .overlay_key
            .is_some()
        {
            match (*c)
                .overlay_key
                .expect("non-null function pointer")(c, (*c).overlay_data, event)
            {
                0 => return 0 as i32,
                1 => {
                    server_client_clear_overlay(c);
                    return 0 as i32;
                }
                _ => {}
            }
        }
        server_client_clear_overlay(c);
        let session = &*s;
        let current_winlink = &*session.current();
        let window = &*current_winlink.window();
        wp = window.active();
        if server_client_handle_dead_key(wp, (*event).key) != 0 {
            return 0 as i32;
        }
        if !wp.is_null()
            && {
                let pane = &*wp;
                let window = &*pane.window();
                wp == window.modal()
            }
            && (*wp)
                .flags
                .contains(PaneFlags::CLOSEONCANCEL)
            && ((*event).key == Key::from_char('\u{1b}')
                || (*event).key == Key::from_char('c') | KeyModifiers::CTRL)
        {
            server_kill_pane(wp);
            return 0 as i32;
        }
        if !wp.is_null()
            && (*wp)
                .flags
                .contains(PaneFlags::CAPTUREALLKEYS)
            && (*wp)
                .modes
                .is_empty()
            && !(*event)
                .key
                .is_mouse()
        {
            if !(*wp)
                .flags
                .contains(PaneFlags::EXITED)
            {
                let session = &*s;
                window_pane_key(wp, c, s, session.current(), (*event).key, &raw mut (*event).m);
                return 0 as i32;
            }
        }
        if server_client_handle_menu_key(c, event) != 0 {
            return 0 as i32;
        }
        if !(*c)
            .prompt
            .is_null()
        {
            match status_prompt_key(c, (*event).key, &raw mut (*event).m) {
                prompt_key_result::PROMPT_KEY_HANDLED | prompt_key_result::PROMPT_KEY_CLOSE => {
                    return 0 as i32;
                }
                prompt_key_result::PROMPT_KEY_NOT_HANDLED | prompt_key_result::PROMPT_KEY_MOVE | _ => {}
            }
        }
        let session = &*s;
        let current_winlink = &*session.current();
        let window_pointer = current_winlink.window();
        let window = &*window_pointer;
        wp = window.active();
        if wp.is_null() || window_pane_has_prompt(wp) == 0 {
            wp = crate::mux::window::window_pane_first(window_pointer);
            while !wp.is_null() {
                if window_pane_has_prompt(wp) != 0 && window_pane_is_visible(wp) != 0 {
                    break;
                }
                wp = crate::mux::window::window_pane_next(window_pointer, wp);
            }
        }
        if !wp.is_null() && window_pane_has_prompt(wp) != 0 && window_pane_is_visible(wp) != 0 {
            match window_pane_prompt_key(wp, c, (*event).key, &raw mut (*event).m) {
                prompt_key_result::PROMPT_KEY_HANDLED
                | prompt_key_result::PROMPT_KEY_CLOSE
                | prompt_key_result::PROMPT_KEY_MOVE => return 0 as i32,
                prompt_key_result::PROMPT_KEY_NOT_HANDLED => {
                    if (*event)
                        .key
                        .is_mouse()
                    {
                        return 0 as i32;
                    }
                }
                _ => {}
            }
        }
    }
    item = cmdq_get_callback1(
        b"server_client_key_callback\0".as_ptr() as *const ::core::ffi::c_char,
        move |item, io| server_client_key_callback(item, event, io),
    );
    if !after.is_null() {
        (*event).client = c as *mut client;
        (*c).references += 1;
        item = cmdq_insert_after(after, item);
        if !next.is_null() {
            *next = item;
        }
        return 1 as i32;
    }
    cmdq_append(c, item);
    return 1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_handle_key(
    mut c: *mut client,
    mut event: *mut key_event,
) -> ::core::ffi::c_int {
    return server_client_handle_key0(c, event, ptr::null_mut(), ptr::null_mut());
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
            TtyDriverEvent::Input {
                source,
                ..
            }
            | TtyDriverEvent::Ack {
                source,
                ..
            }
            | TtyDriverEvent::Terminal {
                source,
                ..
            } => *source,
        };
        let mut client = server_clients.tqh_first;
        while !client.is_null() {
            let client_ref = &*client;
            let native_tty = &*client_ref
                .tty
                .native;
            if native_tty.source == Some(source) {
                break;
            }
            client = (*client)
                .entry
                .tqe_next;
        }
        if client.is_null() {
            return;
        }
        let tty = &raw mut (*client).tty;
        match event {
            TtyDriverEvent::Input {
                bytes,
                ..
            } => {
                if crate::terminal::tty_keys::tty_keys_feed(tty, &bytes).is_err() {
                    fatal(
                        b"out of memory\0"
                            .as_ptr()
                            .cast(),
                    );
                }
            }
            TtyDriverEvent::Ack {
                bytes,
                ..
            } => {
                if (*client).redraw != 0 {
                    (*client).redraw = (*client)
                        .redraw
                        .saturating_sub(bytes);
                } else {
                    let _ = tty_block_maybe(tty);
                }
            }
            TtyDriverEvent::Terminal {
                cause,
                ..
            } => {
                if !matches!(cause, TtyTerminalCause::Cancelled) {
                    let tty = &*tty;
                    let native_tty = &*tty.native;
                    if native_tty
                        .requested_stop
                        .is_none()
                    {
                        server_client_lost(client);
                    }
                }
            }
        }
    });
}

pub(crate) unsafe fn server_client_loop(driver: &mut crate::app::driver::RoleDriver) {
    let mut c: *mut client = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    driver.dispatch_deadline_turn(|io, due| unsafe {
        match due.owner {
            crate::runtime::deadline::DeadlineOwner::Tty {
                resource,
                epoch,
            } => {
                let mut client = server_clients.tqh_first;
                while !client.is_null() {
                    let client_ref = &*client;
                    let native_tty = &*client_ref
                        .tty
                        .native;
                    if native_tty.resource == Some(resource)
                        && native_tty
                            .source
                            .is_some_and(|source| source.epoch() == epoch)
                    {
                        tty_handle_deadline(&raw mut (*client).tty, due);
                        break;
                    }
                    client = (*client)
                        .entry
                        .tqe_next;
                }
            }
            crate::runtime::deadline::DeadlineOwner::Input(_) => {
                input_handle_deadline(io.core_handle(), due);
            }
            DeadlineOwner::Client(key) => {
                let client = io
                    .core_handle()
                    .with_registry(|registry| registry.client(key));
                if let Some(client) = client {
                    match due.kind {
                        DeadlineKind::ClientOverlay
                        | DeadlineKind::ClientKeyRepeat
                        | DeadlineKind::ClientClick
                        | DeadlineKind::ClientExit => server_client_handle_deadline(client.as_ptr(), due),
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
                let session = io
                    .core_handle()
                    .with_registry(|registry| {
                        registry
                            .session_mut(key)
                            .map(|session| session as *mut session)
                    });
                if let Some(session) = session {
                    crate::mux::session::session_handle_deadline(session, due);
                }
            }
            DeadlineOwner::Window(key) => {
                let window = io
                    .core_handle()
                    .with_registry(|registry| {
                        registry
                            .window_mut(key)
                            .map(|window| window as *mut window)
                    });
                if let Some(window) = window {
                    match due.kind {
                        DeadlineKind::WindowSilenceAlert => {
                            crate::mux::alerts::alerts_handle_silence_due(window, due)
                        }
                        DeadlineKind::WindowName => crate::mux::names::names_handle_due(window, due),
                        DeadlineKind::WindowOffset => {
                            crate::terminal::screen_write::screen_write_handle_offset_due(window, due)
                        }
                        _ => {}
                    }
                }
            }
            DeadlineOwner::Pane(key) => {
                let pane = io
                    .core_handle()
                    .with_registry(|registry| {
                        registry
                            .pane_mut(key)
                            .map(|pane| pane as *mut window_pane)
                    });
                if let Some(pane) = pane {
                    match due.kind {
                        DeadlineKind::PaneResize => server_client_handle_resize_due(pane, due),
                        DeadlineKind::PaneSynchronizedOutput => {
                            crate::terminal::screen_write::screen_write_handle_synchronized_output_due(pane, due)
                        }
                        DeadlineKind::PaneScrollbar => {
                            crate::mux::window::window_pane_handle_scrollbar_due(pane, due)
                        }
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
            DeadlineOwner::UiMode {
                pane: key,
                instance,
            } => {
                let pane = io
                    .core_handle()
                    .with_registry(|registry| {
                        registry
                            .pane_mut(key)
                            .map(|pane| pane as *mut window_pane)
                    });
                if let Some(pane) = pane {
                    let mode = (*pane)
                        .modes
                        .iter()
                        .copied()
                        .find(|&mode| (*mode).instance == Some(instance));
                    if let Some(mode) = mode {
                        match due.kind {
                            DeadlineKind::WindowClock => {
                                crate::ui::window_clock::window_clock_handle_deadline(mode, due)
                            }
                            DeadlineKind::DisplayPanes => {
                                crate::ui::window_panes::window_panes_handle_deadline(mode, due)
                            }
                            DeadlineKind::CopyDrag | DeadlineKind::CopyRefresh => {
                                crate::ui::window_copy::window_copy_handle_deadline(mode, due)
                            }
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    });
    w = windows_first();
    while !w.is_null() {
        server_client_check_window_resize(w);
        w = windows_next(w);
    }
    w = windows_first();
    while !w.is_null() {
        wp = crate::mux::window::window_pane_first(w);
        while !wp.is_null() {
            if (*wp)
                .flags
                .contains(PaneFlags::STYLECHANGED)
            {
                wme = (*wp).current_mode();
                if !wme.is_null() {
                    crate::mux::window::window_mode_call(wme, |mode| mode.style_changed(wme));
                }
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        w = windows_next(w);
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        let next = (*c)
            .entry
            .tqe_next;
        if (*c).flags & CLIENT_TERMINAL as u64 != 0 {
            match tty_drive(&raw mut (*c).tty, driver) {
                crate::terminal::tty::TtyDriveOutcome::Suspended => {
                    (*c).flags |= CLIENT_SUSPENDED as u64;
                    let client = &mut *c;
                    let native_tty = &mut *client
                        .tty
                        .native;
                    if let Some(command) = native_tty
                        .pending_lock
                        .take()
                    {
                        proc_send(
                            (*c).peer,
                            msgtype::MSG_LOCK,
                            -1,
                            command
                                .as_ptr()
                                .cast(),
                            command.len(),
                        );
                    } else {
                        proc_send((*c).peer, msgtype::MSG_SUSPEND, -1, ptr::null(), 0);
                    }
                }
                crate::terminal::tty::TtyDriveOutcome::Closed {
                    notify_peer,
                } => {
                    if notify_peer {
                        proc_send((*c).peer, msgtype::MSG_EXITED, -1, ptr::null(), 0);
                    }
                    if (*c).flags & CLIENT_DEAD as u64 != 0 {
                        server_client_lost_finish(c);
                        c = next;
                        continue;
                    }
                }
                crate::terminal::tty::TtyDriveOutcome::None => {}
            }
        }
        server_client_check_exit(c, 0 as i32);
        let client = &*c;
        let has_current = if client
            .session
            .is_null()
        {
            false
        } else {
            let session = &*client.session;
            !session
                .current()
                .is_null()
        };
        if has_current {
            server_client_check_modes(c);
            server_client_check_redraw(c);
            server_client_reset_state(c);
            if (*c).flags & (CLIENT_TERMINAL | CLIENT_CONTROL) as u64 == CLIENT_TERMINAL as u64 {
                tty_submit_output(&raw mut (*c).tty);
            }
        }
        c = next;
    }
    w = windows_first();
    while !w.is_null() {
        wp = crate::mux::window::window_pane_first(w);
        while !wp.is_null() {
            if crate::mux::window::window_pane_fd(wp).is_some() {
                server_client_check_pane_resize(wp);
                server_client_check_pane_buffer(wp);
            }
            (*wp)
                .flags
                .remove(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::ACTIVITY);
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        check_window_name(w);
        w = windows_next(w);
    }
    w = windows_first();
    while !w.is_null() {
        wp = crate::mux::window::window_pane_first(w);
        while !wp.is_null() {
            window_pane_send_theme_update(wp);
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        w = windows_next(w);
    }
}
unsafe extern "C" fn server_client_check_window_resize(mut w: *mut window) {
    let mut wl: *mut winlink = ptr::null_mut();
    if !(*w).flags & WINDOW_RESIZE != 0 {
        return;
    }
    wl = window_winlinks_first(w);
    while !wl.is_null() {
        let winlink = &*wl;
        let session = &*winlink.session();
        if session.attached != 0 as u32 && session.current() == wl {
            break;
        }
        wl = window_winlinks_next(w, wl);
    }
    if wl.is_null() {
        return;
    }
    log_debug(
        b"%s: resizing window @%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_client_check_window_resize\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
    );
    resize_window(w, (*w).new_sx, (*w).new_sy, (*w).new_xpixel as i32, (*w).new_ypixel as i32);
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
        (*wp)
            .id
            .get(),
    );
}
unsafe extern "C" fn server_client_check_pane_resize(mut wp: *mut window_pane) {
    let mut r: *mut window_pane_resize = ptr::null_mut();
    let mut first: *mut window_pane_resize = ptr::null_mut();
    let mut last: *mut window_pane_resize = ptr::null_mut();
    let mut delay = Duration::from_millis(250);
    if (*wp)
        .resize_queue
        .tqh_first
        .is_null()
    {
        return;
    }
    let model = (*wp)
        .model
        .expect("registered pane has no model handle");
    let key = (*wp)
        .key
        .expect("registered pane has no model key");
    let owner = DeadlineOwner::Pane(key);
    if model.is_armed(owner, DeadlineKind::PaneResize) {
        return;
    }
    log_debug(
        b"%s: %%%u needs to be resized\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_client_check_pane_resize\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp)
            .id
            .get(),
    );
    r = (*wp)
        .resize_queue
        .tqh_first;
    while !r.is_null() {
        log_debug(
            b"queued resize: %ux%u -> %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*r).osx,
            (*r).osy,
            (*r).sx,
            (*r).sy,
        );
        r = (*r)
            .entry
            .tqe_next;
    }
    first = (*wp)
        .resize_queue
        .tqh_first;
    last = *(*((*wp)
        .resize_queue
        .tqh_last as *mut window_pane_resizes))
        .tqh_last;
    if first == last {
        window_pane_send_resize(wp, (*first).sx, (*first).sy);
        if !(*first)
            .entry
            .tqe_next
            .is_null()
        {
            let first_resize = &mut *first;
            let next_resize = &mut *first_resize
                .entry
                .tqe_next;
            next_resize
                .entry
                .tqe_prev = first_resize
                .entry
                .tqe_prev;
        } else {
            (*wp)
                .resize_queue
                .tqh_last = (*first)
                .entry
                .tqe_prev;
        }
        *(*first)
            .entry
            .tqe_prev = (*first)
            .entry
            .tqe_next;
        free(first as *mut ::core::ffi::c_void);
    } else if (*last).sx != (*first).osx || (*last).sy != (*first).osy {
        window_pane_send_resize(wp, (*last).sx, (*last).sy);
        window_pane_clear_resizes(wp, ptr::null_mut());
    } else {
        let last_resize = &*last;
        let previous_resizes = &*(last_resize
            .entry
            .tqe_prev as *mut window_pane_resizes);
        r = *previous_resizes.tqh_last;
        window_pane_send_resize(wp, (*r).sx, (*r).sy);
        window_pane_clear_resizes(wp, last);
        delay = Duration::from_millis(10);
    }
    let order = (*wp)
        .resize_deadline_order
        .expect("registered pane has no resize deadline order");
    model
        .try_arm(owner, DeadlineKind::PaneResize, order, Instant::now() + delay)
        .unwrap_or_else(|_| {
            fatal(
                b"out of memory\0"
                    .as_ptr()
                    .cast(),
            )
        });
}
unsafe extern "C" fn server_client_check_pane_buffer(mut wp: *mut window_pane) {
    let mut minimum: usize = 0;
    let mut c: *mut client = ptr::null_mut();
    let mut wpo: *mut window_pane_offset = ptr::null_mut();
    let mut off: i32 = 1 as i32;
    let mut flag: i32 = 0;
    let mut attached_clients: u32 = 0 as u32;
    let mut new_size: usize = 0;
    minimum = (*wp)
        .offset
        .used;
    if crate::mux::window::window_pane_pipe_fd(wp).is_some()
        && (*wp)
            .pipe_offset
            .used
            < minimum
    {
        minimum = (*wp)
            .pipe_offset
            .used;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c)
            .session
            .is_null()
        {
            attached_clients += 1;
            if !(*c).flags & CLIENT_CONTROL as u64 != 0 {
                off = 0 as i32;
            } else {
                wpo = control_pane_offset(c, wp, &raw mut flag);
                if wpo.is_null() {
                    if flag == 0 {
                        off = 0 as i32;
                    }
                } else {
                    if flag == 0 {
                        off = 0 as i32;
                    }
                    window_pane_get_new_data(wp, wpo, &raw mut new_size);
                    log_debug(
                        b"%s: %s has %zu bytes used and %zu left for %%%u\0".as_ptr()
                            as *const ::core::ffi::c_char,
                        b"server_client_check_pane_buffer\0".as_ptr() as *const ::core::ffi::c_char,
                        (*c).name,
                        (*wpo).used - (*wp).base_offset,
                        new_size,
                        (*wp)
                            .id
                            .get(),
                    );
                    if (*wpo).used < minimum {
                        minimum = (*wpo).used;
                    }
                }
            }
        }
        c = (*c)
            .entry
            .tqe_next;
    }
    if attached_clients == 0 as u32 {
        off = 0 as i32;
    }
    minimum -= (*wp).base_offset;
    if minimum != 0 as usize {
        log_debug(
            b"%s: %%%u has %zu minimum (of %zu) bytes used\0".as_ptr() as *const ::core::ffi::c_char,
            b"server_client_check_pane_buffer\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp)
                .id
                .get(),
            minimum,
            window_pane_input_len(wp),
        );
        window_pane_drain_input(wp, minimum);
        (*wp).base_offset += minimum;
    }
    log_debug(
        b"%s: pane %%%u is %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_client_check_pane_buffer\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp)
            .id
            .get(),
        if off != 0 {
            b"off\0".as_ptr() as *const ::core::ffi::c_char
        } else {
            b"on\0".as_ptr() as *const ::core::ffi::c_char
        },
    );
    #[cfg(soma_internal_resource_probe)]
    crate::runtime::probe::observe_pane_maintenance(
        (*wp)
            .id
            .get(),
        attached_clients,
        window_pane_input_len(wp),
        crate::mux::window::window_pane_pipe_fd(wp).is_some(),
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
    mut mode: *mut ScreenMode,
    mut cx: *mut u32,
    mut cy: *mut u32,
) -> i32 {
    let mut tty: *mut tty = &raw mut (*c).tty;
    let mut r: *mut visible_ranges = ptr::null_mut();
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut px: i32 = 0;
    let mut py: i32 = 0;
    if window_pane_has_prompt(wp) == 0 {
        return 0 as i32;
    }
    (*mode).remove(ScreenMode::CURSOR);
    tty_window_offset(tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
    if status_at_line(c) == 0 as i32 {
        py = (*wp).yoff;
    } else {
        py = (*wp).yoff + (*wp).sy as i32 - 1;
    }
    px = (*wp).xoff + (*wp).prompt_cx as i32;
    if px < ox as i32 || px > (ox + sx) as i32 || py < oy as i32 || py > (oy + sy) as i32 {
        return 1 as i32;
    }
    *cx = px as u32 - ox;
    *cy = py as u32 - oy;
    r = window_visible_ranges(wp, *cx as i32, *cy as i32, 1 as u32, ptr::null_mut());
    if window_position_is_visible(r, *cx) != 0 {
        if status_at_line(c) == 0 as i32 {
            *cy += status_line_size(c);
        }
        (*mode).insert(ScreenMode::CURSOR);
    }
    return 1 as i32;
}
unsafe extern "C" fn server_client_reset_state(mut c: *mut client) {
    let mut tty: *mut tty = &raw mut (*c).tty;
    let client = &*c;
    let session = &*client.session;
    let current_winlink = &*session.current();
    let mut w: *mut window = current_winlink.window();
    let window = &*w;
    let mut wp: *mut window_pane = window.active();
    let mut r#loop: *mut window_pane = ptr::null_mut();
    let mut s: *mut Screen = ptr::null_mut();
    let mut oo: *mut OptionStore = session.options;
    let mut mode = ScreenMode::empty();
    let mut cursor: i32 = 0;
    let mut saved_block = TtyFlags::empty();
    let mut pane_mode = ScreenMode::empty();
    let mut cx: u32 = 0 as u32;
    let mut cy: u32 = 0 as u32;
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut prompt: u32 = 0 as u32;
    let mut sb_w: u32 = 0;
    let mut r: *mut visible_ranges = ptr::null_mut();
    if (*c).flags & (CLIENT_CONTROL | CLIENT_SUSPENDED) as u64 != 0 {
        return;
    }
    saved_block = (*tty).flags & TtyFlags::BLOCK;
    (*tty).flags &= !TtyFlags::BLOCK;
    if (*c)
        .overlay_draw
        .is_some()
    {
        if (*c)
            .overlay_mode
            .is_some()
        {
            s = (*c)
                .overlay_mode
                .expect("non-null function pointer")(
                c, (*c).overlay_data, &raw mut cx, &raw mut cy
            );
        }
    } else if !(*w)
        .menu
        .is_null()
    {
        menu_get_cursor((*w).menu, &raw mut cx, &raw mut cy);
        s = menu_screen((*w).menu);
    } else if !wp.is_null()
        && (*c)
            .prompt
            .is_null()
    {
        s = (*wp).screen;
    } else {
        s = (*c)
            .status
            .active;
    }
    if !s.is_null() {
        mode = (*s).mode;
    }
    if log_get_level() != 0 as i32 {
        log_debug(
            b"%s: client %s mode %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"server_client_reset_state\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            ::std::ffi::CString::from(mode).as_ptr(),
        );
    }
    tty_region_off(tty);
    tty_margin_off(tty);
    if !(*c)
        .prompt
        .is_null()
    {
        prompt = 1 as u32;
        status_prompt_cursor(c, &raw mut cx, &raw mut cy);
    } else if !wp.is_null()
        && (*c)
            .overlay_draw
            .is_none()
    {
        if !(*w)
            .menu
            .is_null()
        {
            tty_window_offset(tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
            if cx < ox || cx >= ox + sx || cy < oy || cy >= oy + sy {
                mode.remove(ScreenMode::CURSOR);
            } else {
                cx -= ox;
                cy -= oy;
                if status_at_line(c) == 0 as i32 {
                    cy += status_line_size(c);
                }
            }
            prompt = 1 as u32;
        } else {
            prompt = server_client_prompt_cursor(c, wp, &raw mut mode, &raw mut cx, &raw mut cy) as u32;
        }
        if prompt == 0 {
            cursor = 0 as i32;
            pane_mode = (*wp)
                .base
                .mode;
            tty_window_offset(tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
            if (*wp).xoff + (*s).cursor_x as i32 >= ox as i32
                && (*wp).xoff + (*s).cursor_x as i32 <= ox as i32 + sx as i32
                && (*wp).yoff + (*s).cursor_y as i32 >= oy as i32
                && (*wp).yoff + (*s).cursor_y as i32 <= oy as i32 + sy as i32
            {
                cursor = 1 as i32;
                cx = ((*wp).xoff + (*s).cursor_x as i32 - ox as i32) as u32;
                cy = ((*wp).yoff + (*s).cursor_y as i32 - oy as i32) as u32;
                r = window_visible_ranges(wp, cx as i32, cy as i32, 1 as u32, ptr::null_mut());
                if window_position_is_visible(r, cx) == 0 {
                    cursor = 0 as i32;
                }
                if window_pane_scrollbar_overlay_visible(wp) != 0 {
                    sb_w = (*wp)
                        .scrollbar_style
                        .scrollbar_width() as u32;
                    if sb_w > (*wp).sx {
                        sb_w = (*wp).sx;
                    }
                    if sb_w != 0 as u32 && (*w).sb_pos == PANE_SCROLLBARS_LEFT {
                        if (*s).cursor_x < sb_w {
                            cursor = 0 as i32;
                        }
                    } else if sb_w != 0 as u32 && (*s).cursor_x >= (*wp).sx - sb_w {
                        cursor = 0 as i32;
                    }
                }
                if status_at_line(c) == 0 as i32 {
                    cy += status_line_size(c);
                }
            }
            if cursor == 0 {
                mode.remove(ScreenMode::CURSOR);
            }
        }
    } else if (*c)
        .overlay_mode
        .is_none()
        || s.is_null()
    {
        mode.remove(ScreenMode::CURSOR);
    }
    if !pane_mode.contains(ScreenMode::SYNC) {
        log_debug(
            b"%s: cursor to %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"server_client_reset_state\0".as_ptr() as *const ::core::ffi::c_char,
            cx,
            cy,
        );
        tty_cursor(tty, cx, cy);
    } else {
        mode.remove(ScreenMode::CURSOR_MODES);
        mode |= (*tty).mode & ScreenMode::CURSOR_MODES;
        s = ptr::null_mut();
    }
    if options_get_number(oo, b"mouse\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
        if (*c)
            .overlay_draw
            .is_none()
            && (*w)
                .menu
                .is_null()
        {
            mode.remove(ScreenMode::ALL_MOUSE_MODES);
            r#loop = crate::mux::window::window_pane_first(w);
            while !r#loop.is_null() {
                let pane = &*r#loop;
                let screen = &*pane.screen;
                if screen
                    .mode
                    .contains(ScreenMode::MOUSE_ALL)
                {
                    mode.insert(ScreenMode::MOUSE_ALL);
                }
                r#loop = crate::mux::window::window_pane_next(w, r#loop);
            }
        }
        if options_get_number(oo, b"focus-follows-mouse\0".as_ptr() as *const ::core::ffi::c_char) != 0
            || (*w).sb == PANE_SCROLLBARS_MODAL
            || (*w).sb == PANE_SCROLLBARS_AUTOHIDE
        {
            mode.insert(ScreenMode::MOUSE_ALL);
        } else if !mode.contains(ScreenMode::MOUSE_ALL) {
            mode.insert(ScreenMode::MOUSE_BUTTON);
        }
    }
    if (*c)
        .overlay_draw
        .is_none()
        && prompt != 0
    {
        mode.remove(ScreenMode::BRACKET_PASTE);
    }
    tty_update_mode(tty, mode, s);
    tty_reset(tty);
    tty_sync_end(tty);
    (*tty).flags |= saved_block;
}
unsafe fn server_client_repeat_deadline(mut c: *mut client) {
    if (*c).flags & CLIENT_REPEAT as u64 != 0 {
        server_client_set_key_table(c, ptr::null());
        (*c).flags &= !CLIENT_REPEAT as u64;
        server_status_client(c);
    }
}
unsafe fn server_client_click_deadline(mut c: *mut client) {
    let mut event: *mut key_event = ptr::null_mut();
    log_debug(b"click timer expired\0".as_ptr() as *const ::core::ffi::c_char);
    if (*c).flags & CLIENT_TRIPLECLICK as u64 != 0 {
        event = xcalloc(1 as usize, size_of::<key_event>()) as *mut key_event;
        (*event).key = Key::DOUBLECLICK;
        (*event).m = (*c).click_event;
        if server_client_handle_key(c, event) == 0 {
            free((*event).buf as *mut ::core::ffi::c_void);
            free(event as *mut ::core::ffi::c_void);
        }
    }
    (*c).flags &= !(CLIENT_DOUBLECLICK | CLIENT_TRIPLECLICK) as u64;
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
    if (*c).flags & (CLIENT_DEAD | CLIENT_SUSPENDED) as u64 != 0 {
        return;
    }
    if (*c).flags & CLIENT_EXITED as u64 != 0 {
        log_debug(
            b"%s: %s took too long to exit\0".as_ptr() as *const ::core::ffi::c_char,
            b"server_client_exit_timer\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        server_client_lost(c);
    } else if (*c).flags & CLIENT_EXIT as u64 != 0 {
        log_debug(
            b"%s: %s took too long to flush\0".as_ptr() as *const ::core::ffi::c_char,
            b"server_client_exit_timer\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
        );
        server_client_check_exit(c, 1 as i32);
    }
}

pub(crate) unsafe fn server_client_handle_deadline(c: *mut client, due: DueDeadline) {
    let (_, key) = server_client_core(c);
    assert_eq!(due.owner, DeadlineOwner::Client(key), "client deadline owner changed");
    match due.kind {
        DeadlineKind::ClientOverlay => server_client_clear_overlay(c),
        DeadlineKind::ClientKeyRepeat => server_client_repeat_deadline(c),
        DeadlineKind::ClientClick => server_client_click_deadline(c),
        DeadlineKind::ClientExit => server_client_exit_deadline(c),
        _ => panic!("unexpected client deadline kind: {:?}", due.kind),
    }
}

unsafe extern "C" fn server_client_check_exit(mut c: *mut client, mut force: i32) {
    let mut name: *const ::core::ffi::c_char = (*c).exit_session;
    let mut data: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut size: usize = 0;
    let mut msize: usize = 0;
    if (*c).flags & (CLIENT_DEAD | CLIENT_EXITED) as u64 != 0 {
        return;
    }
    if !(*c).flags & CLIENT_EXIT as u64 != 0 {
        return;
    }
    if (*c).flags & CLIENT_CONTROL as u64 != 0 {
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
    (*c).flags |= CLIENT_EXITED as u64;
    let (core, key) = server_client_core(c);
    core.disarm(DeadlineOwner::Client(key), DeadlineKind::ClientExit);
    server_client_start_exit_timer(c);
    match (*c).exit_type {
        C2Rust_Unnamed_34::CLIENT_EXIT_RETURN => {
            if !(*c)
                .exit_message
                .is_null()
            {
                msize = strlen((*c).exit_message) + 1;
            } else {
                msize = 0 as usize;
            }
            size = size_of::<i32>() + msize;
            data = xmalloc(size) as *mut ::core::ffi::c_char;
            memcpy(
                data as *mut ::core::ffi::c_void,
                &raw mut (*c).retval as *const ::core::ffi::c_void,
                size_of::<i32>(),
            );
            if !(*c)
                .exit_message
                .is_null()
            {
                memcpy(
                    data.offset(size_of::<i32>() as isize) as *mut ::core::ffi::c_void,
                    (*c).exit_message as *const ::core::ffi::c_void,
                    msize,
                );
            }
            proc_send((*c).peer, msgtype::MSG_EXIT, -1 as i32, data as *const ::core::ffi::c_void, size);
            free(data as *mut ::core::ffi::c_void);
        }
        C2Rust_Unnamed_34::CLIENT_EXIT_SHUTDOWN => {
            proc_send((*c).peer, msgtype::MSG_SHUTDOWN, -1 as i32, ptr::null(), 0 as usize);
        }
        C2Rust_Unnamed_34::CLIENT_EXIT_DETACH => {
            proc_send(
                (*c).peer,
                (*c).exit_msgtype,
                -1 as i32,
                name as *const ::core::ffi::c_void,
                strlen(name) + 1,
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
    let client = &*c;
    let session = &*client.session;
    let current_winlink = &*session.current();
    let mut w: *mut window = current_winlink.window();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    if (*c).flags & (CLIENT_CONTROL | CLIENT_SUSPENDED) as u64 != 0 {
        return;
    }
    if !(*c).flags & CLIENT_REDRAWSTATUS as u64 != 0 {
        return;
    }
    wp = crate::mux::window::window_pane_first(w);
    while !wp.is_null() {
        wme = (*wp).current_mode();
        if !wme.is_null() {
            crate::mux::window::window_mode_call(wme, |mode| mode.update(wme));
        }
        wp = crate::mux::window::window_pane_next(w, wp);
    }
}
unsafe extern "C" fn server_client_any_pane_redraw(mut c: *mut client) -> i32 {
    let mut s: *mut session = (*c).session;
    let session = &*s;
    let current_winlink = &*session.current();
    let mut w: *mut window = current_winlink.window();
    let mut wp: *mut window_pane = ptr::null_mut();
    if (*c).flags & CLIENT_REDRAWWINDOW as u64 != 0 {
        return 1 as i32;
    }
    wp = crate::mux::window::window_pane_first(w);
    while !wp.is_null() {
        if (*wp)
            .flags
            .intersects(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR)
        {
            return 1 as i32;
        }
        wp = crate::mux::window::window_pane_next(w, wp);
    }
    return 0 as i32;
}
unsafe extern "C" fn server_client_check_redraw(mut c: *mut client) {
    let mut s: *mut session = (*c).session;
    let mut tty: *mut tty = &raw mut (*c).tty;
    let session = &*s;
    let current_winlink = &*session.current();
    let mut w: *mut window = current_winlink.window();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut needed: i32 = 0;
    let mut saved_flags = TtyFlags::empty();
    let mut mode: ScreenMode = (*tty).mode;
    let mut n: usize = 0;
    if (*c).flags & (CLIENT_CONTROL | CLIENT_SUSPENDED) as u64 != 0 {
        return;
    }
    if (*c).flags & CLIENT_ALLREDRAWFLAGS as u64 != 0 {
        log_debug(
            b"%s: redraw%s%s%s%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            if (*c).flags & CLIENT_REDRAWWINDOW as u64 != 0 {
                b" window\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
            if (*c).flags & CLIENT_REDRAWSTATUS as u64 != 0 {
                b" status\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
            if (*c).flags & CLIENT_REDRAWBORDERS as u64 != 0 {
                b" borders\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
            if (*c).flags & CLIENT_REDRAWOVERLAY as u64 != 0 {
                b" overlay\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
            if (*c).flags & CLIENT_REDRAWMENU as u64 != 0 {
                b" menu\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
        );
    }
    needed = 0 as i32;
    if (*c).flags as u64 & (CLIENT_ALLREDRAWFLAGS as u64 | CLIENT_REDRAWSCROLLBARS) != 0 {
        needed = 1 as i32;
    } else if server_client_any_pane_redraw(c) != 0 {
        needed = 1 as i32;
    }
    if needed == 0 {
        (*c).flags &= !CLIENT_STATUSFORCE as u64;
        return;
    }
    n = tty_output_len(tty);
    if n != 0 as usize
        || (*tty)
            .flags
            .contains(TtyFlags::BLOCK)
    {
        if n != 0 as usize {
            log_debug(b"%s: redraw deferred (%zu left)\0".as_ptr() as *const ::core::ffi::c_char, (*c).name, n);
        } else {
            log_debug(b"%s: redraw deferred (blocked)\0".as_ptr() as *const ::core::ffi::c_char, (*c).name);
        }
        let (core, _) = server_client_core(c);
        let owner = DeadlineOwner::Role;
        if !core.is_armed(owner, DeadlineKind::Redraw) {
            log_debug(b"redraw timer started\0".as_ptr() as *const ::core::ffi::c_char);
            let order = core
                .role_deadline_order(DeadlineKind::Redraw)
                .unwrap_or_else(|_| {
                    fatal(
                        b"out of memory\0"
                            .as_ptr()
                            .cast(),
                    )
                });
            core.try_arm(owner, DeadlineKind::Redraw, order, Instant::now() + Duration::from_millis(1))
                .unwrap_or_else(|_| {
                    fatal(
                        b"out of memory\0"
                            .as_ptr()
                            .cast(),
                    )
                });
        }
        wp = crate::mux::window::window_pane_first(w);
        while !wp.is_null() {
            if (*wp)
                .flags
                .contains(PaneFlags::REDRAW)
            {
                (*c).flags |= CLIENT_REDRAWWINDOW as u64;
                break;
            } else {
                if (*wp)
                    .flags
                    .contains(PaneFlags::REDRAWSCROLLBAR)
                {
                    (*c).flags = ((*c).flags as u64 | CLIENT_REDRAWSCROLLBARS) as u64;
                }
                wp = crate::mux::window::window_pane_next(w, wp);
            }
        }
        return;
    }
    log_debug(b"%s: redraw needed\0".as_ptr() as *const ::core::ffi::c_char, (*c).name);
    saved_flags = (*tty).flags & (TtyFlags::BLOCK | TtyFlags::FREEZE | TtyFlags::NO_CURSOR);
    (*tty).flags = (*tty).flags & !(TtyFlags::BLOCK | TtyFlags::FREEZE) | TtyFlags::NO_CURSOR;
    if !(*c).flags & CLIENT_REDRAWWINDOW as u64 != 0 {
        wp = crate::mux::window::window_pane_first(w);
        while !wp.is_null() {
            if (*wp)
                .flags
                .contains(PaneFlags::REDRAW)
            {
                log_debug(
                    b"%s: redraw pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
                    b"server_client_check_redraw\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp)
                        .id
                        .get(),
                );
                redraw_pane(c, wp);
            } else if (*wp)
                .flags
                .contains(PaneFlags::REDRAWSCROLLBAR)
                || (*c).flags as u64 & CLIENT_REDRAWSCROLLBARS != 0
            {
                log_debug(
                    b"%s: redraw scrollbar %%%u\0".as_ptr() as *const ::core::ffi::c_char,
                    b"server_client_check_redraw\0".as_ptr() as *const ::core::ffi::c_char,
                    (*wp)
                        .id
                        .get(),
                );
                redraw_pane_scrollbar(c, wp);
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
    }
    if (*c).flags & CLIENT_ALLREDRAWFLAGS as u64 != 0 {
        if options_get_number((*s).options, b"set-titles\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
            server_client_set_title(c);
            server_client_set_path(c);
        }
        server_client_set_progress_bar(c);
        redraw_screen(c);
    }
    (*tty).flags = (*tty).flags & !TtyFlags::NO_CURSOR | saved_flags & TtyFlags::NO_CURSOR;
    tty_update_mode(tty, mode, ptr::null_mut());
    (*tty).flags = (*tty).flags & !(TtyFlags::BLOCK | TtyFlags::FREEZE | TtyFlags::NO_CURSOR) | saved_flags;
    (*c).flags = ((*c).flags as u64
        & !(CLIENT_ALLREDRAWFLAGS as u64 | CLIENT_REDRAWSCROLLBARS | CLIENT_STATUSFORCE as u64))
        as u64;
    (*c).redraw = tty_output_len(tty);
    log_debug(b"%s: redraw added %zu bytes\0".as_ptr() as *const ::core::ffi::c_char, (*c).name, (*c).redraw);
}
unsafe extern "C" fn server_client_set_title(mut c: *mut client) {
    let mut s: *mut session = (*c).session;
    let mut template: *const ::core::ffi::c_char = ptr::null();
    let mut title: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    template = options_get_string((*s).options, b"set-titles-string\0".as_ptr() as *const ::core::ffi::c_char);
    let (core, _) = server_client_core(c);
    ft = format_create(core, c, ptr::null_mut(), FORMAT_NONE, 0 as i32);
    format_defaults(ft, c, ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
    title = format_expand_time(ft, template);
    if (*c)
        .title
        .is_null()
        || strcmp(title, (*c).title) != 0 as i32
    {
        free((*c).title as *mut ::core::ffi::c_void);
        (*c).title = xstrdup(title);
        tty_set_title(&raw mut (*c).tty, (*c).title);
    }
    free(title as *mut ::core::ffi::c_void);
    format_free(ft);
}
unsafe extern "C" fn server_client_set_path(mut c: *mut client) {
    let mut s: *mut session = (*c).session;
    let mut path: *const ::core::ffi::c_char = ptr::null();
    let session = &*s;
    let current_winlink_pointer = session.current();
    if current_winlink_pointer.is_null() {
        return;
    }
    let current_winlink = &*current_winlink_pointer;
    let window = &*current_winlink.window();
    let active_pointer = window.active();
    if active_pointer.is_null() {
        return;
    }
    let active_pane = &*active_pointer;
    path = active_pane
        .base
        .path
        .as_deref()
        .map_or(c"".as_ptr(), ::core::ffi::CStr::as_ptr);
    if (*c)
        .path
        .is_null()
        || strcmp(path, (*c).path) != 0 as i32
    {
        free((*c).path as *mut ::core::ffi::c_void);
        (*c).path = xstrdup(path);
        tty_set_path(&raw mut (*c).tty, (*c).path);
    }
}
unsafe extern "C" fn server_client_set_progress_bar(mut c: *mut client) {
    let mut s: *mut session = (*c).session;
    let mut pane_pb: *mut progress_bar = ptr::null_mut();
    let session = &*s;
    let current_winlink_pointer = session.current();
    if current_winlink_pointer.is_null() {
        return;
    }
    let current_winlink = &*current_winlink_pointer;
    let window = &*current_winlink.window();
    let active_pointer = window.active();
    if active_pointer.is_null() {
        return;
    }
    let active_pane = &mut *active_pointer;
    pane_pb = &raw mut active_pane
        .base
        .progress_bar;
    if (*pane_pb)
        .state
        .0
        == (*c)
            .progress_bar
            .state
            .0
        && (*pane_pb).progress
            == (*c)
                .progress_bar
                .progress
    {
        return;
    }
    memcpy(
        &raw mut (*c).progress_bar as *mut ::core::ffi::c_void,
        pane_pb as *const ::core::ffi::c_void,
        size_of::<progress_bar>(),
    );
    tty_set_progress_bar(&raw mut (*c).tty, &raw mut (*c).progress_bar);
}
unsafe fn server_client_dispatch(
    message: Option<&mut PeerMessage>,
    mut arg: *mut ::core::ffi::c_void,
    driver: &mut crate::app::driver::RoleDriver,
) {
    let mut c: *mut client = arg as *mut client;
    let mut datalen: isize = 0;
    let mut s: *mut session = ptr::null_mut();
    let mut old_sx: u32 = 0;
    let mut old_sy: u32 = 0;
    if (*c).flags & CLIENT_DEAD as u64 != 0 {
        return;
    }
    let Some(message) = message else {
        server_client_lost(c);
        return;
    };
    let (core, key) = server_client_core(c);
    let file_scope = FileScope::Client(key);
    let header = message.header();
    datalen = message
        .payload()
        .len() as isize;
    '_bad: {
        match header.message_type {
            107 | 108 | 105 | 109 | 100 | 111 | 104 | 110 | 101 | 112 | 102 | 106 => {
                if server_client_dispatch_identify(c, message, driver) != 0 as i32 {
                    break '_bad;
                }
            }
            200 => {
                if server_client_dispatch_command(c, message) != 0 as i32 {
                    break '_bad;
                }
            }
            208 => {
                if datalen != 0 as isize {
                    break '_bad;
                } else if (*c).flags & CLIENT_CONTROL as u64 == 0 {
                    server_client_update_latest(c);
                    old_sx = (*c)
                        .tty
                        .width;
                    old_sy = (*c)
                        .tty
                        .height;
                    tty_resize(&raw mut (*c).tty);
                    tty_repeat_requests(&raw mut (*c).tty, 0 as i32);
                    recalculate_sizes();
                    if (*c)
                        .overlay_resize
                        .is_none()
                    {
                        server_client_clear_overlay(c);
                    } else {
                        (*c).overlay_resize
                            .expect("non-null function pointer")(c, (*c).overlay_data);
                    }
                    server_redraw_client(c);
                    if !(*c)
                        .session
                        .is_null()
                    {
                        server_client_fire_resized(c, old_sx, old_sy);
                    }
                }
            }
            205 => {
                if datalen != 0 as isize {
                    break '_bad;
                } else {
                    server_client_set_session(c, ptr::null_mut());
                    recalculate_sizes();
                    if (*c).flags & CLIENT_TERMINAL as u64 != 0 {
                        tty_close(&raw mut (*c).tty);
                    } else {
                        proc_send((*c).peer, msgtype::MSG_EXITED, -1, ptr::null(), 0);
                    }
                }
            }
            216 | 215 => {
                if datalen != 0 as isize {
                    break '_bad;
                } else if (*c).flags & CLIENT_SUSPENDED as u64 != 0 {
                    (*c).flags &= !CLIENT_SUSPENDED as u64;
                    if !((*c).fd == -1 as i32
                        || (*c)
                            .session
                            .is_null())
                    {
                        s = (*c).session;
                        if gettimeofday(&raw mut (*c).activity_time, NULL) != 0 as i32 {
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
                if datalen != 0 as isize {
                    break '_bad;
                } else if server_client_dispatch_shell(c) != 0 as i32 {
                    break '_bad;
                }
            }
            305 => {
                if file_write_ready(core, file_scope, message) != 0 as i32 {
                    break '_bad;
                }
            }
            308 => {
                if file_write_done(core, file_scope, message) != 0 as i32 {
                    break '_bad;
                }
            }
            301 => {
                if file_read_data(core, file_scope, message) != 0 as i32 {
                    break '_bad;
                }
            }
            302 => {
                if file_read_done(core, file_scope, message) != 0 as i32 {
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
        header.message_type,
    );
    proc_kill_peer((*c).peer);
}
unsafe fn server_client_read_only(
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    cmdq_error_fmt(item, |message| message.bytes(b"client is read-only"));
    return Err(CmdError);
}
unsafe fn server_client_default_command(
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut c: *mut client = cmdq_get_client(item);
    let mut cmdlist: *mut cmd_list = ptr::null_mut();
    let mut new_item: *mut cmdq_item = ptr::null_mut();
    cmdlist =
        options_get_command(global_options, b"default-client-command\0".as_ptr() as *const ::core::ffi::c_char);
    if (*c).flags & CLIENT_READONLY as u64 != 0 && cmd_list_all_have(cmdlist, CmdEntryFlags::READ_ONLY) == 0 {
        new_item = cmdq_get_callback1(
            b"server_client_read_only\0".as_ptr() as *const ::core::ffi::c_char,
            |item, io| server_client_read_only(item, io),
        );
    } else {
        new_item = cmdq_get_command(cmdlist, ptr::null_mut());
    }
    cmdq_insert_after(item, new_item);
    return Ok(CmdFlow::Normal);
}
unsafe fn server_client_command_done(
    mut item: *mut cmdq_item,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut c: *mut client = cmdq_get_client(item);
    if !(*c).flags & CLIENT_ATTACHED as u64 != 0 {
        (*c).flags |= CLIENT_EXIT as u64;
    } else if !(*c).flags & CLIENT_EXIT as u64 != 0 {
        if (*c).flags & CLIENT_CONTROL as u64 != 0 {
            control_ready(c);
        }
        tty_send_requests(&raw mut (*c).tty);
    }
    return Ok(CmdFlow::Normal);
}
unsafe fn server_client_dispatch_command(mut c: *mut client, message: &mut PeerMessage) -> i32 {
    let mut data: msg_command = msg_command {
        argc: 0,
    };
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut len: usize = 0;
    let mut argc: i32 = 0 as i32;
    let mut argv: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut new_item: *mut cmdq_item = ptr::null_mut();
    if (*c).flags & CLIENT_EXIT as u64 != 0 {
        return 0 as i32;
    }
    let datalen = message
        .payload()
        .len();
    if datalen < size_of::<msg_command>() {
        return -1 as i32;
    }
    let payload = message
        .payload_mut()
        .as_mut_ptr();
    memcpy(
        &raw mut data as *mut ::core::ffi::c_void,
        payload.cast::<::core::ffi::c_void>(),
        size_of::<msg_command>(),
    );
    buf = payload
        .cast::<::core::ffi::c_char>()
        .offset(size_of::<msg_command>() as isize);
    len = datalen - size_of::<msg_command>();
    if len > 0 as usize && *buf.offset((len - 1) as isize) as i32 != '\0' as i32 {
        return -1 as i32;
    }
    '_error: {
        if cmd_unpack_argv(buf, len, data.argc, &raw mut argv) != 0 as i32 {
            cause = xstrdup(b"command too long\0".as_ptr() as *const ::core::ffi::c_char);
        } else {
            argc = data.argc;
            if argc == 0 as i32 {
                new_item = cmdq_get_callback1(
                    b"server_client_default_command\0".as_ptr() as *const ::core::ffi::c_char,
                    |item, io| server_client_default_command(item, io),
                );
            } else {
                let values = args_from_vector(argc, argv);
                match cmd_parse_from_arguments(&values, ptr::null_mut()) {
                    Err(error) => {
                        cause = xstrdup(
                            error
                                .message()
                                .as_ptr(),
                        );
                        break '_error;
                    }
                    Ok(list) => {
                        drop(values);
                        cmd_free_argv(argc, argv);
                        if (*c).flags & CLIENT_READONLY as u64 != 0 && !list.all_have(CmdEntryFlags::READ_ONLY) {
                            new_item = cmdq_get_callback1(
                                b"server_client_read_only\0".as_ptr() as *const ::core::ffi::c_char,
                                |item, io| server_client_read_only(item, io),
                            );
                        } else {
                            new_item = cmdq_get_command(std::rc::Rc::as_ptr(&list).cast_mut(), ptr::null_mut());
                        }
                    }
                }
            }
            cmdq_append(c, new_item);
            cmdq_append(
                c,
                cmdq_get_callback1(
                    b"server_client_command_done\0".as_ptr() as *const ::core::ffi::c_char,
                    |item, io| server_client_command_done(item, io),
                ),
            );
            return 0 as i32;
        }
    }
    cmd_free_argv(argc, argv);
    cmdq_append(c, cmdq_get_error(cause));
    free(cause as *mut ::core::ffi::c_void);
    (*c).flags |= CLIENT_EXIT as u64;
    return 0 as i32;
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
    message: &mut PeerMessage,
) -> i32 {
    let received = message.take_descriptor();
    let fd = received
        .as_ref()
        .map_or(-1, |received| received.as_raw_fd());
    *slot = received;
    fd
}

unsafe fn server_client_dispatch_identify(
    mut c: *mut client,
    message: &mut PeerMessage,
    driver: &mut crate::app::driver::RoleDriver,
) -> i32 {
    let mut data: *const ::core::ffi::c_char = ptr::null();
    let mut home: *const ::core::ffi::c_char = ptr::null();
    let mut datalen: usize = 0;
    let mut flags: i32 = 0;
    let mut feat: i32 = 0;
    let mut longflags: u64 = 0;
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
    if (*c).flags & CLIENT_IDENTIFIED as u64 != 0 {
        return -1 as i32;
    }
    let header = message.header();
    data = message
        .payload()
        .as_ptr()
        .cast::<::core::ffi::c_char>();
    datalen = message
        .payload()
        .len();
    match header.message_type {
        109 => {
            if datalen != size_of::<i32>() {
                return -1 as i32;
            }
            memcpy(
                &raw mut feat as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                size_of::<i32>(),
            );
            (*c).term_features |= feat;
            log_debug(
                b"client %p IDENTIFY_FEATURES %s\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                tty_get_features(feat).as_ptr(),
            );
        }
        100 => {
            if datalen != size_of::<i32>() {
                return -1 as i32;
            }
            memcpy(
                &raw mut flags as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                size_of::<i32>(),
            );
            (*c).flags |= flags as u64;
            log_debug(b"client %p IDENTIFY_FLAGS %#x\0".as_ptr() as *const ::core::ffi::c_char, c, flags);
        }
        111 => {
            if datalen != size_of::<u64>() {
                return -1 as i32;
            }
            memcpy(
                &raw mut longflags as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                size_of::<u64>(),
            );
            (*c).flags |= longflags;
            log_debug(
                b"client %p IDENTIFY_LONGFLAGS %#llx\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                longflags as u64,
            );
        }
        101 => {
            if datalen == 0 as usize || *data.offset((datalen - 1) as isize) as i32 != '\0' as i32 {
                return -1 as i32;
            }
            (*c).term_name = xstrdup(data);
            log_debug(b"client %p IDENTIFY_TERM %s\0".as_ptr() as *const ::core::ffi::c_char, c, data);
        }
        112 => {
            if datalen == 0 as usize || *data.offset((datalen - 1) as isize) as i32 != '\0' as i32 {
                return -1 as i32;
            }
            (*c).term_caps = xreallocarray(
                (*c).term_caps as *mut ::core::ffi::c_void,
                ((*c).term_ncaps + 1) as usize,
                size_of::<*mut ::core::ffi::c_char>(),
            ) as *mut *mut ::core::ffi::c_char;
            let c2rust_fresh0 = (*c).term_ncaps;
            (*c).term_ncaps += 1;
            *(*c)
                .term_caps
                .offset(c2rust_fresh0 as isize) = xstrdup(data);
            log_debug(b"client %p IDENTIFY_TERMINFO %s\0".as_ptr() as *const ::core::ffi::c_char, c, data);
        }
        102 => {
            if datalen == 0 as usize || *data.offset((datalen - 1) as isize) as i32 != '\0' as i32 {
                return -1 as i32;
            }
            (*c).ttyname = xstrdup(data);
            log_debug(b"client %p IDENTIFY_TTYNAME %s\0".as_ptr() as *const ::core::ffi::c_char, c, data);
        }
        108 => {
            if datalen == 0 as usize || *data.offset((datalen - 1) as isize) as i32 != '\0' as i32 {
                return -1 as i32;
            }
            if access(data, X_OK) == 0 as i32 {
                (*c).cwd = xstrdup(data);
            } else {
                home = find_home();
                if !home.is_null() {
                    (*c).cwd = xstrdup(home);
                } else {
                    (*c).cwd = xstrdup(b"/\0".as_ptr() as *const ::core::ffi::c_char);
                }
            }
            log_debug(b"client %p IDENTIFY_CWD %s\0".as_ptr() as *const ::core::ffi::c_char, c, data);
        }
        104 => {
            if datalen != 0 as usize {
                return -1 as i32;
            }
            let fd = server_client_receive_descriptor(&mut client_identified(c).stdin, message);
            log_debug(b"client %p IDENTIFY_STDIN %d\0".as_ptr() as *const ::core::ffi::c_char, c, fd);
        }
        110 => {
            if datalen != 0 as usize {
                return -1 as i32;
            }
            let fd = server_client_receive_descriptor(&mut client_identified(c).stdout, message);
            log_debug(b"client %p IDENTIFY_STDOUT %d\0".as_ptr() as *const ::core::ffi::c_char, c, fd);
        }
        105 => {
            if datalen == 0 as usize || *data.offset((datalen - 1) as isize) as i32 != '\0' as i32 {
                return -1 as i32;
            }
            if !(strchr(data, '=' as i32) as *const ::core::ffi::c_char).is_null() {
                environment::put((*c).environ, data, false);
            }
            log_debug(b"client %p IDENTIFY_ENVIRON %s\0".as_ptr() as *const ::core::ffi::c_char, c, data);
        }
        107 => {
            if datalen != size_of::<i32>() {
                return -1 as i32;
            }
            memcpy(
                &raw mut (*c).pid as *mut ::core::ffi::c_void,
                data as *const ::core::ffi::c_void,
                size_of::<i32>(),
            );
            log_debug(
                b"client %p IDENTIFY_CLIENTPID %ld\0".as_ptr() as *const ::core::ffi::c_char,
                c,
                (*c).pid as i64,
            );
        }
        _ => {}
    }
    if header.message_type != msgtype::MSG_IDENTIFY_DONE.0 as i32 as u32 {
        return 0 as i32;
    }
    (*c).flags |= CLIENT_IDENTIFIED as u64;
    if (*c)
        .term_name
        .is_null()
        || *(*c).term_name as i32 == '\0' as i32
    {
        free((*c).term_name as *mut ::core::ffi::c_void);
        (*c).term_name = xstrdup(b"unknown\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if !(*c)
        .ttyname
        .is_null()
        && *(*c).ttyname as i32 != '\0' as i32
    {
        name = xstrdup((*c).ttyname);
    } else {
        xasprintf(&raw mut name, b"client-%ld\0".as_ptr() as *const ::core::ffi::c_char, (*c).pid as i64);
    }
    (*c).name = name;
    log_debug(b"client %p name is %s\0".as_ptr() as *const ::core::ffi::c_char, c, (*c).name);
    if (*c).flags & CLIENT_CONTROL as u64 != 0 {
        control_start(c);
    } else if let Some(stdin) = client_identified(c)
        .stdin
        .take()
    {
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
        let client = &mut *c;
        let native_tty = &mut *client
            .tty
            .native;
        native_tty.resource = Some(resource);
        native_tty.source = Some(source);
        native_tty.progress = Some(progress);
        native_tty.lifecycle = crate::terminal::tty::TtyNativeLifecycle::Idle;
        if tty_init(&raw mut (*c).tty, c) != 0 as i32 {
            let mut io = driver.io_context();
            let _ = io
                .resources_mut()
                .begin_quiesce(resource, crate::runtime::io::QuiesceIntent::Close);
            let _ = io
                .resources_mut()
                .finish_quiesce(resource);
            (*c).fd = -1 as i32;
        } else {
            tty_resize(&raw mut (*c).tty);
            (*c).flags |= CLIENT_TERMINAL as u64;
        }
        // A terminal client writes through its TTY, so stdout is closed here
        // exactly as upstream closes it.
        client_identified(c).stdout = None;
    }
    if (*c).flags & (CLIENT_CONTROL | CLIENT_TERMINAL) as u64 != 0 {
        events_fire_client(b"client-created\0".as_ptr() as *const ::core::ffi::c_char, c);
    }
    if (*c).flags as u64 & (CLIENT_BRACKETPASTING | CLIENT_ASSUMEPASTING) != 0
        && current_time - (*c).paste_time > CLIENT_PASTE_TIME_LIMIT as i64
    {
        log_debug(b"%s: paste time limit exceeded\0".as_ptr() as *const ::core::ffi::c_char, (*c).name);
        (*c).flags = ((*c).flags as u64 & !(CLIENT_BRACKETPASTING | CLIENT_ASSUMEPASTING)) as u64;
    }
    if !(*c).flags & CLIENT_EXIT as u64 != 0 && cfg_finished == 0 && c == server_clients.tqh_first {
        start_cfg();
    }
    return 0 as i32;
}
unsafe extern "C" fn server_client_dispatch_shell(mut c: *mut client) -> i32 {
    let mut shell: *const ::core::ffi::c_char = ptr::null();
    shell = options_get_string(global_s_options, b"default-shell\0".as_ptr() as *const ::core::ffi::c_char);
    if checkshell(shell) == 0 {
        shell = _PATH_BSHELL.as_ptr();
    }
    proc_send((*c).peer, msgtype::MSG_SHELL, -1 as i32, shell as *const ::core::ffi::c_void, strlen(shell) + 1);
    proc_kill_peer((*c).peer);
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_get_cwd(
    mut c: *mut client,
    mut s: *mut session,
) -> *const ::core::ffi::c_char {
    let mut home: *const ::core::ffi::c_char = ptr::null();
    if cfg_finished == 0 && !cfg_client.is_null() {
        return (*cfg_client).cwd;
    }
    if !c.is_null()
        && (*c)
            .session
            .is_null()
        && !(*c)
            .cwd
            .is_null()
    {
        return (*c).cwd;
    }
    if !s.is_null()
        && (*s)
            .cwd
            .is_some()
    {
        return (*s).cwd_ptr();
    }
    if !c.is_null()
        && {
            s = (*c).session;
            !s.is_null()
        }
        && (*s)
            .cwd
            .is_some()
    {
        return (*s).cwd_ptr();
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
) -> u64 {
    if strcmp(next, b"pause-after\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        (*c).pause_age = 0 as u32;
        return CLIENT_CONTROL_PAUSEAFTER as u64;
    }
    if sscanf(next, b"pause-after=%u\0".as_ptr() as *const ::core::ffi::c_char, &raw mut (*c).pause_age)
        == 1 as i32
    {
        // Wraps like C: pause-after is an external u_int, stored as milliseconds.
        (*c).pause_age = (*c)
            .pause_age
            .wrapping_mul(1000);
        return CLIENT_CONTROL_PAUSEAFTER as u64;
    }
    if strcmp(next, b"no-output\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        return CLIENT_CONTROL_NOOUTPUT as u64;
    }
    if strcmp(next, b"wait-exit\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        return CLIENT_CONTROL_WAITEXIT as u64;
    }
    if strcmp(next, b"new-layouts\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        return CLIENT_CONTROL_NEWLAYOUTS as u64;
    }
    return 0 as u64;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_set_flags(mut c: *mut client, mut flags: *const ::core::ffi::c_char) {
    let mut s: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut copy: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut next: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut flag: u64 = 0;
    let mut not: i32 = 0;
    copy = xstrdup(flags);
    s = copy;
    loop {
        next = strsep(&raw mut s, b",\0".as_ptr() as *const ::core::ffi::c_char);
        if next.is_null() {
            break;
        }
        not = (*next as i32 == '!' as i32) as i32;
        if not != 0 {
            next = next.offset(1);
        }
        if (*c).flags & CLIENT_CONTROL as u64 != 0 {
            flag = server_client_control_flags(c, next);
        } else {
            flag = 0 as u64;
        }
        if strcmp(next, b"read-only\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            flag = CLIENT_READONLY as u64;
        } else if strcmp(next, b"ignore-size\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            flag = CLIENT_IGNORESIZE as u64;
        } else if strcmp(next, b"no-detach-on-destroy\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
            flag = CLIENT_NO_DETACH_ON_DESTROY as u64;
        }
        if flag == 0 as u64 {
            continue;
        }
        log_debug(b"client %s set flag %s\0".as_ptr() as *const ::core::ffi::c_char, (*c).name, next);
        if not != 0 {
            if (*c).flags & CLIENT_READONLY as u64 != 0 {
                flag &= !CLIENT_READONLY as u64;
            }
            (*c).flags &= !flag;
        } else {
            (*c).flags |= flag;
        }
        if flag == CLIENT_CONTROL_NOOUTPUT as u64 {
            control_reset_offsets(c);
        }
    }
    free(copy as *mut ::core::ffi::c_void);
    proc_send(
        (*c).peer,
        msgtype::MSG_FLAGS,
        -1 as i32,
        &raw mut (*c).flags as *const ::core::ffi::c_void,
        size_of::<u64>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_get_flags(mut c: *mut client) -> *const ::core::ffi::c_char {
    static mut s: [::core::ffi::c_char; 256] = [0; 256];
    let mut tmp: [::core::ffi::c_char; 32] = [0; 32];
    *(&raw mut s as *mut ::core::ffi::c_char) = '\0' as ::core::ffi::c_char;
    if (*c).flags & CLIENT_ATTACHED as u64 != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"attached,\0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_FOCUSED as u64 != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"focused,\0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_CONTROL as u64 != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"control-mode,\0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_IGNORESIZE as u64 != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"ignore-size,\0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags as u64 & CLIENT_NO_DETACH_ON_DESTROY != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"no-detach-on-destroy,\0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_CONTROL_NOOUTPUT as u64 != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"no-output,\0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags as u64 & CLIENT_CONTROL_WAITEXIT != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"wait-exit,\0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags as u64 & CLIENT_CONTROL_NEWLAYOUTS != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"new-layouts,\0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags as u64 & CLIENT_CONTROL_PAUSEAFTER != 0 {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 32]>(),
            b"pause-after=%u,\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).pause_age / 1000,
        );
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            &raw mut tmp as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_READONLY as u64 != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"read-only,\0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_SUSPENDED as u64 != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"suspended,\0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if (*c).flags & CLIENT_UTF8 as u64 != 0 {
        strlcat(
            &raw mut s as *mut ::core::ffi::c_char,
            b"UTF-8,\0".as_ptr() as *const ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 256]>(),
        );
    }
    if *(&raw mut s as *mut ::core::ffi::c_char) as i32 != '\0' as i32 {
        s[strlen(&raw mut s as *mut ::core::ffi::c_char) - 1] = '\0' as ::core::ffi::c_char;
    }
    return &raw mut s as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn server_client_remove_pane(mut wp: *mut window_pane) {
    let mut c: *mut client = ptr::null_mut();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c)
            .tty
            .mouse_last_pane
            == (*wp)
                .id
                .get() as i32
        {
            (*c).tty
                .mouse_last_pane = -1 as i32;
            (*c).tty
                .mouse_drag_update = None;
            (*c).tty
                .mouse_scrolling = false;
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
pub(crate) unsafe fn server_client_print(mut c: *mut client, mut parse: i32, bytes: &[u8]) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let mut sanitized: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut escaped: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut terminated = Vec::new();
    let msg: *mut ::core::ffi::c_char;
    if parse == 0 {
        utf8_stravisx(
            &raw mut escaped,
            bytes
                .as_ptr()
                .cast(),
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
            .unwrap_or_else(|_| {
                fatal(
                    b"out of memory\0"
                        .as_ptr()
                        .cast(),
                )
            });
        terminated.extend_from_slice(bytes);
        if terminated
            .last()
            .copied()
            != Some(0)
        {
            terminated.push(0);
        }
        msg = terminated
            .as_mut_ptr()
            .cast();
    }
    log_debug(
        b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"server_client_print\0".as_ptr() as *const ::core::ffi::c_char,
        msg,
    );
    if !c.is_null() {
        if (*c)
            .session
            .is_null()
            || (*c).flags & CLIENT_CONTROL as u64 != 0
        {
            if !(*c).flags & CLIENT_UTF8 as u64 != 0 {
                sanitized = utf8_sanitize(msg);
                if (*c).flags & CLIENT_CONTROL as u64 != 0 {
                    control_write_fmt(c, |line| line.c_str(sanitized));
                } else {
                    file_print_fmt(c, |message| {
                        message.c_str(sanitized);
                        message.bytes(b"\n");
                    });
                }
                free(sanitized as *mut ::core::ffi::c_void);
            } else if (*c).flags & CLIENT_CONTROL as u64 != 0 {
                control_write_fmt(c, |line| line.c_str(msg));
            } else {
                file_print_fmt(c, |message| {
                    message.c_str(msg);
                    message.bytes(b"\n");
                });
            }
        } else {
            let client = &*c;
            let session = &*client.session;
            let current_winlink = &*session.current();
            let window = &*current_winlink.window();
            wp = window.active();
            wme = (*wp).current_mode();
            if wme.is_null() || !ptr::eq((*wme).mode, &window_view_mode) {
                window_pane_set_mode(
                    wp,
                    ptr::null_mut(),
                    &raw const window_view_mode,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                );
            }
            if parse != 0 {
                let mut buffer = Buffer::new();
                let printable = if bytes.is_empty() { bytes } else { terminated.as_slice() };
                buffer
                    .append(printable)
                    .unwrap_or_else(|_| {
                        fatal(
                            b"out of memory\0"
                                .as_ptr()
                                .cast(),
                        )
                    });
                loop {
                    let Some(line) = buffer
                        .take_line_bytes(crate::runtime::evbuffer_eol_style::EVBUFFER_EOL_LF)
                        .unwrap_or_else(|_| {
                            fatal(
                                b"out of memory\0"
                                    .as_ptr()
                                    .cast(),
                            )
                        })
                    else {
                        break;
                    };
                    window_copy_add(wp, 1 as i32, |added| added.bytes(&line));
                }
                let remaining = buffer.as_bytes();
                if !remaining.is_empty() {
                    window_copy_add(wp, 1 as i32, |added| added.bytes(remaining));
                }
            } else {
                window_copy_add(wp, 0 as i32, |added| added.c_str(msg));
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
        events_fire_client(b"client-light-theme\0".as_ptr() as *const ::core::ffi::c_char, c);
    } else {
        (*c).theme = client_theme::THEME_DARK;
        events_fire_client(b"client-dark-theme\0".as_ptr() as *const ::core::ffi::c_char, c);
    }
    if (*c)
        .theme
        .0
        != old.0
    {
        server_client_update_theme_colours(c);
        if (*c)
            .tty
            .flags
            .contains(TtyFlags::OPENED)
        {
            tty_invalidate(&raw mut (*c).tty);
        }
        server_redraw_client(c);
    }
    tty_repeat_requests(&raw mut (*c).tty, 1 as i32);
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
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    use super::*;
    use crate::ipc::codec::WIRE_HEADER_LEN;
    use crate::ipc::owned::PeerMessageHeader;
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
                ptr::addr_of_mut!((*pointer).tty).write(crate::terminal::tty::tty::new());
                ptr::addr_of_mut!((*pointer).identified).write(OpaqueBox::new(IdentifiedDescriptors::default()));
                (*pointer).fd = -1;
            }
            Self {
                storage,
            }
        }

        fn pointer(&mut self) -> *mut client {
            self.storage
                .as_mut_ptr()
        }

        /// Deliver one identification message carrying `descriptor`, or none
        /// at all, and report the raw number the server logged.
        fn identify(&mut self, slot: Slot, descriptor: Option<UnixStream>) -> i32 {
            let c = self.pointer();
            unsafe {
                let mut message = identify_message(descriptor);
                let identified = client_identified(c);
                let logged = server_client_receive_descriptor(
                    match slot {
                        Slot::Stdin => &mut identified.stdin,
                        Slot::Stdout => &mut identified.stdout,
                    },
                    &mut message,
                );
                assert!(
                    message
                        .descriptor()
                        .is_none(),
                    "the carrier must be left with nothing to close"
                );
                drop(message);
                logged
            }
        }

        fn take(&mut self, slot: Slot) -> Option<Descriptor<OwnedFd>> {
            let c = self.pointer();
            unsafe {
                match slot {
                    Slot::Stdin => client_identified(c)
                        .stdin
                        .take(),
                    Slot::Stdout => client_identified(c)
                        .stdout
                        .take(),
                }
            }
        }

        fn holds(&mut self, slot: Slot) -> bool {
            let c = self.pointer();
            unsafe {
                match slot {
                    Slot::Stdin => client_identified(c)
                        .stdin
                        .is_some(),
                    Slot::Stdout => client_identified(c)
                        .stdout
                        .is_some(),
                }
            }
        }
    }

    impl Drop for IdentifyingClient {
        fn drop(&mut self) {
            // The server frees a client as a `client`, not as raw storage, so
            // the fixture has to drop the same fields the server would.
            let c = self.pointer();
            unsafe { ptr::drop_in_place(ptr::addr_of_mut!((*c).identified)) };
        }
    }

    #[derive(Clone, Copy)]
    enum Slot {
        Stdin,
        Stdout,
    }

    /// One `MSG_IDENTIFY_STDIN`/`STDOUT` frame as the dispatch delivers it:
    /// no payload, and the descriptor owned by the message until a consumer
    /// takes it.
    fn identify_message(descriptor: Option<UnixStream>) -> PeerMessage {
        PeerMessage::from_parts(
            PeerMessageHeader {
                message_type: msgtype::MSG_IDENTIFY_STDIN.0,
                encoded_len: WIRE_HEADER_LEN as u32,
                peer_id: 0,
                process_id: 0,
            },
            Vec::new(),
            descriptor.map(|descriptor| Descriptor::owned(OwnedFd::from(descriptor))),
        )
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
        assert_eq!(live_counts().descriptors, baseline + 1, "the replaced descriptor is still being counted");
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
        assert_eq!(live_counts().descriptors, baseline, "a handed-over descriptor must stop being counted here");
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
