use std::os::fd::{FromRawFd, OwnedFd};

use crate::app::driver::{CoreStep, IoContext};
use crate::app::endpoint::{
    EndpointCloseError, EndpointHandle, NativeEndpoint, begin_close_set, poll_close_set,
};
use crate::app::file::{file_cancel, file_read};
use crate::app::server::clients as server_clients;
use crate::app::server_client::server_client_unref;
pub use crate::app::server_client::{client, client_theme, mouse_event, prompt};
use crate::command::cmd::cmd_retval;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{cmd_find_from_pane, cmd_find_from_window};
use crate::command::cmd_pipe_pane::{
    OwnedPipePaneRequest, cancel_pipe_pane_request, commit_pipe_pane_request,
    complete_pipe_pane_request, fail_pipe_pane_close,
};
use crate::command::cmd_queue::cmdq_get_client;
use crate::mux::model::{ClientFileKey, ModelHandle, PaneKey, WindowKey};
use crate::mux::session::session_has;
pub use crate::mux::session::{options, session};
use crate::mux::spawn::{OwnedRespawnRequest, cancel_respawn_request, commit_respawn_request};
use crate::mux::{PaneId, WindowId};
use crate::platform::libc_bindings::strtonum;
use crate::process::job_driver::{JobDriverEvent, JobTerminalCause};
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;
use crate::terminal::grid::grid_cells_look_equal;
pub use crate::terminal::grid::{grid, grid_cell, utf8_data};
pub use crate::terminal::screen::{
    hyperlinks, progress_bar, progress_bar_state, screen, screen_cursor_style, screen_sel,
    screen_titles, screen_write_cline,
};
use crate::terminal::screen::{
    screen_free, screen_init, screen_resize, screen_set_default_cursor, screen_set_title,
};
pub use crate::terminal::style::{
    format_tree, style, style_align, style_default_type, style_line_entry, style_list, style_range,
    style_range_type, style_ranges,
};
use crate::terminal::style::{
    style_ranges_free, style_ranges_get_range, style_ranges_init,
    style_set_scrollbar_style_from_option,
};
use crate::terminal::tty::{tty_default_colours, tty_update_window_offset};
use crate::ui::status::status_at_line;
pub use crate::ui::status::status_prompt_input_cb;
use std::collections::{BTreeMap, VecDeque};
use std::ops::Bound;

pub use crate::command::arguments::args;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::spawn::spawn_editor_state;
pub use crate::terminal::input::input_ctx;
use crate::terminal::input::{input_free, input_init, input_parse_buffer, input_parse_pane};
pub use crate::ui::menu::menu_data;
pub use crate::ui::prompt::{
    prompt_create_data, prompt_free_cb, prompt_input_cb, prompt_key_result, prompt_result,
    prompt_type,
};

use crate::control::control_write_output;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_int, event_payload_set_pane, event_payload_set_string,
    event_payload_set_target, event_payload_set_uint, event_payload_set_window,
};
use crate::events::{events_fire, events_fire_pane, events_fire_window};

unsafe extern "C" {
    #[link_name = "soma_bufferevent_free"]
    unsafe fn bufferevent_free(bufev: *mut bufferevent);
    #[link_name = "soma_bufferevent_get_input"]
    unsafe fn bufferevent_get_input(bufev: *mut bufferevent) -> *mut evbuffer;
    #[link_name = "soma_bufferevent_get_output"]
    unsafe fn bufferevent_get_output(bufev: *mut bufferevent) -> *mut evbuffer;
    #[link_name = "soma_bufferevent_write"]
    unsafe fn bufferevent_write(
        bufev: *mut bufferevent,
        data: *const ::core::ffi::c_void,
        size: size_t,
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_bufferevent_enable"]
    unsafe fn bufferevent_enable(
        bufev: *mut bufferevent,
        event: ::core::ffi::c_short,
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_bufferevent_disable"]
    unsafe fn bufferevent_disable(
        bufev: *mut bufferevent,
        event: ::core::ffi::c_short,
    ) -> ::core::ffi::c_int;
    #[link_name = "soma_bufferevent_new"]
    unsafe fn bufferevent_new(
        fd: ::core::ffi::c_int,
        readcb: bufferevent_data_cb,
        writecb: bufferevent_data_cb,
        errorcb: bufferevent_event_cb,
        cbarg: *mut ::core::ffi::c_void,
    ) -> *mut bufferevent;
    unsafe fn xmalloc(_: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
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
    static mut global_options: *mut options;
    static mut global_w_options: *mut options;
    unsafe fn setblocking(_: ::core::ffi::c_int, _: ::core::ffi::c_int);
    unsafe fn clean_name(
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn options_create(_: *mut options) -> *mut options;
    unsafe fn options_free(_: *mut options);
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn args_has(_: *mut args, _: u_char) -> ::core::ffi::c_int;
    unsafe fn cmd_free_argv(_: ::core::ffi::c_int, _: *mut *mut ::core::ffi::c_char);
    unsafe fn cmd_mouse_at(
        _: *mut window_pane,
        _: *mut mouse_event,
        _: *mut u_int,
        _: *mut u_int,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmdq_continue(_: *mut cmdq_item);
    unsafe fn alerts_queue(_: *mut window, _: ::core::ffi::c_int);
    static mut marked_pane: cmd_find_state;
    unsafe fn server_clear_marked();
    unsafe fn server_check_marked() -> ::core::ffi::c_int;
    unsafe fn server_status_session(_: *mut session);
    unsafe fn server_redraw_window(_: *mut window);
    unsafe fn server_redraw_window_borders(_: *mut window);
    unsafe fn server_status_window(_: *mut window);
    unsafe fn server_kill_pane(_: *mut window_pane);
    unsafe fn server_destroy_pane(_: *mut window_pane, _: ::core::ffi::c_int);
    unsafe fn prompt_set_options(_: *mut prompt_create_data, _: *mut session);
    unsafe fn prompt_create(_: *const prompt_create_data) -> *mut prompt;
    unsafe fn prompt_free(_: *mut prompt);
    unsafe fn prompt_incremental_start(_: *mut prompt);
    unsafe fn prompt_key(
        _: *mut prompt,
        _: key_code,
        _: *mut ::core::ffi::c_int,
    ) -> prompt_key_result;
    unsafe fn prompt_mouse(
        _: *mut prompt,
        _: u_int,
        _: u_int,
        _: u_int,
        _: *mut ::core::ffi::c_int,
    ) -> prompt_key_result;
    unsafe fn prompt_update(
        _: *mut prompt,
        _: *const ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
    );
    unsafe fn prompt_closed(_: *mut prompt) -> ::core::ffi::c_int;
    unsafe fn prompt_type_string(_: prompt_type) -> *const ::core::ffi::c_char;
    unsafe fn input_key_pane(
        _: *mut window_pane,
        _: key_code,
        _: *mut mouse_event,
    ) -> ::core::ffi::c_int;
    unsafe fn colour_totheme(_: ::core::ffi::c_int) -> client_theme;
    unsafe fn colour_palette_init(_: *mut colour_palette);
    unsafe fn colour_palette_free(_: *mut colour_palette);
    unsafe fn colour_palette_get(
        _: *mut colour_palette,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn colour_palette_from_option(_: *mut colour_palette, _: *mut options);
    unsafe fn grid_view_string_cells(
        _: *mut grid,
        _: u_int,
        _: u_int,
        _: u_int,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn screen_write_stop_sync(_: *mut window_pane);
    unsafe fn screen_write_clear_dirty(_: *mut window_pane);
    unsafe fn redraw_invalidate_scene(_: *mut window);
    unsafe fn layout_free_cell(_: *mut layout_cell, _: ::core::ffi::c_int);
    unsafe fn layout_fix_panes(_: *mut window, _: *mut window_pane);
    unsafe fn layout_init(_: *mut window, _: *mut window_pane);
    unsafe fn layout_free(_: *mut window, _: ::core::ffi::c_int);
    unsafe fn layout_assign_pane(_: *mut layout_cell, _: *mut window_pane, _: ::core::ffi::c_int);
    unsafe fn layout_floating_pane(
        _: *mut window,
        _: *mut window_pane,
        _: *mut layout_geometry,
    ) -> *mut layout_cell;
    static window_copy_mode: window_mode;
    static window_view_mode: window_mode;
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatal(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
    unsafe fn menu_destroy(_: *mut window);
    unsafe fn menu_resize(_: *mut menu_data, _: *mut window);
    unsafe fn spawn_editor_finish(_: *mut window_pane);
}

unsafe fn allocate_owner_deadline_order(model: ModelHandle) -> DeadlineDispatchOrder {
    model
        .allocate_deadline_order()
        .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()))
}
use crate::config::key_string::key_code_special;
pub use crate::config::key_string::{key_code, key_code_type};
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
pub use crate::platform::libc_bindings::bitstr_t;
use crate::platform::libc_bindings::{
    __ctype_b_loc, fnmatch, free, gethostname, gettimeofday, ioctl, memcpy, memset, regcomp,
    regexec, regfree, strcasecmp, strlen,
};
pub use crate::platform::libc_bindings::{
    FIONREAD, FNM_CASEFOLD, INT_MAX, REG_EXTENDED, REG_ICASE, TIOCSWINSZ, UINT_MAX, pid_t,
    re_dfa_t, regex_t, regmatch_t, size_t, time_t, timeval, u_char, u_int, uint64_t, winsize,
};
pub use crate::runtime::{bufferevent, bufferevent_data_cb, bufferevent_event_cb, evbuffer};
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
pub struct winlinks {
    pub rbh_root: *mut winlink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct winlink {
    pub idx: ::core::ffi::c_int,
    pub session: *mut session,
    pub(crate) window_key: Option<WindowKey>,
    pub window: *mut window,
    pub flags: ::core::ffi::c_int,
    pub entry: C2Rust_Unnamed_19,
    pub wentry: C2Rust_Unnamed_18,
    pub sentry: C2Rust_Unnamed_17,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_17 {
    pub tqe_next: *mut winlink,
    pub tqe_prev: *mut *mut winlink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_18 {
    pub tqe_next: *mut winlink,
    pub tqe_prev: *mut *mut winlink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_19 {
    pub rbe_left: *mut winlink,
    pub rbe_right: *mut winlink,
    pub rbe_parent: *mut winlink,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window {
    pub id: WindowId,
    pub(crate) model: Option<ModelHandle>,
    pub(crate) key: Option<WindowKey>,
    pending_lifecycle: *mut ::core::ffi::c_void,
    pub latest: *mut ::core::ffi::c_void,
    pub name: *mut ::core::ffi::c_char,
    pub(crate) name_deadline_order: Option<DeadlineDispatchOrder>,
    pub name_time: timeval,
    pub(crate) silence_deadline_order: Option<DeadlineDispatchOrder>,
    pub(crate) offset_deadline_order: Option<DeadlineDispatchOrder>,
    pub activity_time: timeval,
    pub creation_time: timeval,
    pub active: *mut window_pane,
    pub modal: *mut window_pane,
    pub modal_last: *mut window_pane,
    pub was_zoomed: *mut window_pane,
    pub last_panes: window_panes,
    pub z_index: window_panes,
    pub panes: window_panes,
    pub lastlayout: ::core::ffi::c_int,
    pub layout_root: *mut layout_cell,
    pub saved_layout_root: *mut layout_cell,
    pub old_layout: *mut ::core::ffi::c_char,
    pub sx: u_int,
    pub sy: u_int,
    pub manual_sx: u_int,
    pub manual_sy: u_int,
    pub xpixel: u_int,
    pub ypixel: u_int,
    pub new_sx: u_int,
    pub new_sy: u_int,
    pub new_xpixel: u_int,
    pub new_ypixel: u_int,
    pub redraw_scene_generation: uint64_t,
    pub menu: *mut menu_data,
    pub menu_last_px: u_int,
    pub menu_last_py: u_int,
    pub last_new_pane_x: u_int,
    pub last_new_pane_y: u_int,
    pub sb: ::core::ffi::c_int,
    pub sb_pos: ::core::ffi::c_int,
    pub inside_cell: grid_cell,
    pub outside_cell: grid_cell,
    pub flags: ::core::ffi::c_int,
    pub alerts_queued: ::core::ffi::c_int,
    pub alerts_entry: C2Rust_Unnamed_22,
    pub options: *mut options,
    pub winlinks: C2Rust_Unnamed_21,
    pub entry: C2Rust_Unnamed_20,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_20 {
    pub rbe_left: *mut window,
    pub rbe_right: *mut window,
    pub rbe_parent: *mut window,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_21 {
    pub tqh_first: *mut winlink,
    pub tqh_last: *mut *mut winlink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_22 {
    pub tqe_next: *mut window,
    pub tqe_prev: *mut *mut window,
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
#[repr(C)]
pub struct window_pane {
    pub id: PaneId,
    pub(crate) model: Option<ModelHandle>,
    pub(crate) key: Option<PaneKey>,
    pending_lifecycle: Option<crate::platform::opaque::OpaqueBox<PanePendingLifecycle>>,
    pub references: ::core::ffi::c_int,
    pub active_point: u_int,
    pub window: *mut window,
    pub options: *mut options,
    pub layout_cell: *mut layout_cell,
    pub saved_layout_cell: *mut layout_cell,
    pub sx: u_int,
    pub sy: u_int,
    pub xoff: ::core::ffi::c_int,
    pub yoff: ::core::ffi::c_int,
    pub flags: ::core::ffi::c_int,
    pub sync_dirty: *mut bitstr_t,
    pub sync_dirty_size: u_int,
    pub sb_slider_y: u_int,
    pub sb_slider_h: u_int,
    pub sb_auto_visible: ::core::ffi::c_int,
    pub sb_auto_hover: ::core::ffi::c_int,
    pub(crate) scrollbar_deadline_order: Option<DeadlineDispatchOrder>,
    pub argc: ::core::ffi::c_int,
    pub argv: *mut *mut ::core::ffi::c_char,
    pub shell: *mut ::core::ffi::c_char,
    pub cwd: *mut ::core::ffi::c_char,
    pub pid: pid_t,
    pub tty: [::core::ffi::c_char; 32],
    pub status: ::core::ffi::c_int,
    pub dead_time: timeval,
    pub wait_item: *mut cmdq_item,
    pub editor: *mut spawn_editor_state,
    pub output_generation: uint64_t,
    pub last_output_time: time_t,
    pub last_prompt_time: time_t,
    pub cmd_start_time: time_t,
    pub cmd_end_time: time_t,
    pub cmd_status: ::core::ffi::c_int,
    pub fd: ::core::ffi::c_int,
    // Native PTY endpoint (WP7); `fd` keeps the raw number for ioctl/osdep
    // while the descriptor is owned by the endpoint's resource root.
    pub endpoint: EndpointHandle,
    pub offset: window_pane_offset,
    pub base_offset: size_t,
    pub resize_queue: window_pane_resizes,
    pub(crate) resize_deadline_order: Option<DeadlineDispatchOrder>,
    pub(crate) sync_deadline_order: Option<DeadlineDispatchOrder>,
    pub ictx: *mut input_ctx,
    pub cached_gc: grid_cell,
    pub cached_active_gc: grid_cell,
    pub cached_dim: u_int,
    pub cached_active_dim: u_int,
    pub palette: colour_palette,
    pub last_theme: client_theme,
    pub border_status_line: style_line_entry,
    pub pipe_fd: ::core::ffi::c_int,
    pub pipe_pid: pid_t,
    pub pipe_endpoint: EndpointHandle,
    pub pipe_offset: window_pane_offset,
    pub screen: *mut screen,
    pub base: screen,
    pub status_screen: screen,
    pub modes: C2Rust_Unnamed_28,
    pub searchstr: *mut ::core::ffi::c_char,
    pub searchregex: ::core::ffi::c_int,
    pub prompt: *mut prompt,
    pub prompt_data: *mut window_pane_prompt,
    pub prompt_cx: u_int,
    pub border_gc_set: ::core::ffi::c_int,
    pub border_gc: grid_cell,
    pub active_border_gc_set: ::core::ffi::c_int,
    pub active_border_gc: grid_cell,
    pub control_bg: ::core::ffi::c_int,
    pub control_fg: ::core::ffi::c_int,
    pub scrollbar_style: style,
    pub r: visible_ranges,
    pub entry: C2Rust_Unnamed_27,
    pub sentry: C2Rust_Unnamed_26,
    pub zentry: C2Rust_Unnamed_25,
    pub tree_entry: C2Rust_Unnamed_24,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneLifecycleResult {
    Ready,
    Pending,
    Busy,
}

enum PaneCloseAction {
    ServerDestroy { notify: bool },
    FinalFree,
    Respawn(OwnedRespawnRequest),
    PipeClose,
    PipeCommand(OwnedPipePaneRequest),
}

struct PaneCloseSet {
    pane: *mut NativeEndpoint,
    pipe: *mut NativeEndpoint,
    started: bool,
    failure_reported: bool,
}

impl PaneCloseSet {
    unsafe fn from_owner(wp: *mut window_pane) -> Self {
        Self {
            pane: (*wp).endpoint.get(),
            pipe: (*wp).pipe_endpoint.get(),
            started: false,
            failure_reported: false,
        }
    }

    unsafe fn pipe_from_owner(wp: *mut window_pane) -> Self {
        Self {
            pane: ::core::ptr::null_mut(),
            pipe: (*wp).pipe_endpoint.get(),
            started: false,
            failure_reported: false,
        }
    }

    fn pointers(&self) -> Vec<*mut NativeEndpoint> {
        [self.pane, self.pipe]
            .into_iter()
            .filter(|endpoint| !endpoint.is_null())
            .collect()
    }
}

impl PaneCloseAction {
    unsafe fn close_set(&self, wp: *mut window_pane) -> PaneCloseSet {
        match self {
            Self::PipeClose | Self::PipeCommand(_) => PaneCloseSet::pipe_from_owner(wp),
            Self::ServerDestroy { .. } | Self::FinalFree | Self::Respawn(_) => {
                PaneCloseSet::from_owner(wp)
            }
        }
    }
}

struct PanePendingLifecycle {
    pane: PaneKey,
    close: Option<PaneCloseSet>,
    action: Option<PaneCloseAction>,
    queued: VecDeque<PaneCloseAction>,
}

struct PaneLifecycleCompletion {
    pane: *mut window_pane,
    key: PaneKey,
    close: PaneCloseSet,
    release_endpoints: bool,
    close_succeeded: bool,
    action: PaneCloseAction,
}

struct WindowCloseOwner {
    pane: PaneKey,
    close: PaneCloseSet,
}

struct WindowCloseSet {
    owners: Vec<WindowCloseOwner>,
    started: bool,
}

impl WindowCloseSet {
    fn pointers(&self) -> Vec<*mut NativeEndpoint> {
        self.owners
            .iter()
            .flat_map(|owner| owner.close.pointers())
            .collect()
    }
}

enum WindowQueuedAction {
    Pane {
        pane: PaneKey,
        action: PaneCloseAction,
    },
    Respawn(OwnedRespawnRequest),
}

struct WindowPendingLifecycle {
    window: WindowKey,
    close: Option<WindowCloseSet>,
    respawn: Option<OwnedRespawnRequest>,
    queued: VecDeque<WindowQueuedAction>,
}

unsafe fn window_pending_lifecycle(w: *mut window) -> Option<&'static mut WindowPendingLifecycle> {
    (*w).pending_lifecycle
        .cast::<WindowPendingLifecycle>()
        .as_mut()
}

unsafe fn window_clear_pending_lifecycle(w: *mut window) {
    let pending = (*w).pending_lifecycle;
    (*w).pending_lifecycle = ::core::ptr::null_mut();
    if !pending.is_null() {
        drop(Box::from_raw(pending.cast::<WindowPendingLifecycle>()));
        window_remove_ref(
            w,
            b"window lifecycle\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_24 {
    pub rbe_left: *mut window_pane,
    pub rbe_right: *mut window_pane,
    pub rbe_parent: *mut window_pane,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_25 {
    pub tqe_next: *mut window_pane,
    pub tqe_prev: *mut *mut window_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_26 {
    pub tqe_next: *mut window_pane,
    pub tqe_prev: *mut *mut window_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_27 {
    pub tqe_next: *mut window_pane,
    pub tqe_prev: *mut *mut window_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane_prompt {
    pub wp_id: u_int,
    pub c: *mut client,
    pub inputcb: status_prompt_input_cb,
    pub freecb: prompt_free_cb,
    pub data: *mut ::core::ffi::c_void,
    pub r#type: prompt_type,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_28 {
    pub tqh_first: *mut window_mode_entry,
    pub tqh_last: *mut *mut window_mode_entry,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_mode_entry {
    pub wp: *mut window_pane,
    pub(crate) instance: Option<crate::runtime::deadline::ModeInstance>,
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
pub struct winlink_stack {
    pub tqh_first: *mut winlink,
    pub tqh_last: *mut *mut winlink,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct pane_lines(pub ::core::ffi::c_uint);
impl pane_lines {
    pub const PANE_LINES_SINGLE: Self = Self(0);
    pub const PANE_LINES_DOUBLE: Self = Self(1);
    pub const PANE_LINES_HEAVY: Self = Self(2);
    pub const PANE_LINES_SIMPLE: Self = Self(3);
    pub const PANE_LINES_NUMBER: Self = Self(4);
    pub const PANE_LINES_SPACES: Self = Self(5);
    pub const PANE_LINES_NONE: Self = Self(6);
    pub const PANE_LINES_ROUNDED: Self = Self(7);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_panes_zindex {
    pub tqh_first: *mut window_pane,
    pub tqh_last: *mut *mut window_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane_tree {
    pub rbh_root: *mut window_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct windows {
    pub rbh_root: *mut window,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane_input_data {
    pub item: *mut cmdq_item,
    pub wp: u_int,
    pub file: Option<ClientFileKey>,
}
pub use crate::platform::libc_bindings::NULL;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const RB_INF: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const DEFAULT_XPIXEL: ::core::ffi::c_int = 16 as ::core::ffi::c_int;
pub const DEFAULT_YPIXEL: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
pub const KEYC_MASK_TYPE: ::core::ffi::c_ulonglong = 0xff00000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_FLAGS: ::core::ffi::c_ulonglong = 0xff000000000000 as ::core::ffi::c_ulonglong;
pub const KEYC_MASK_KEY: ::core::ffi::c_ulonglong = 0xffffffffff as ::core::ffi::c_ulonglong;
pub const MODE_BRACKETPASTE: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const MODE_FOCUSON: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const MODE_THEME_UPDATES: ::core::ffi::c_int = 0x80000 as ::core::ffi::c_int;
pub const WINDOW_PANE_NO_MODE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const WINDOW_PANE_COPY_MODE: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const WINDOW_PANE_VIEW_MODE: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const WINDOW_MODE_HIDE_PANE_STATUS: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINDOW_MODE_NO_STACK: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINDOW_MODE_HIDE_SCROLLBARS: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PANE_REDRAW: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const PANE_FOCUSED: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const PANE_VISITED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PANE_ZOOMED: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const PANE_INPUTOFF: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const PANE_CHANGED: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const PANE_EXITED: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const PANE_STATUSREADY: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const PANE_EMPTY: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const PANE_STYLECHANGED: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;
pub const PANE_THEMECHANGED: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const PANE_UNSEENCHANGES: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const PANE_REDRAWSCROLLBAR: ::core::ffi::c_int = 0x8000 as ::core::ffi::c_int;
pub const PANE_DESTROYED: ::core::ffi::c_int = 0x10000 as ::core::ffi::c_int;
pub const PANE_FLOATOVERZOOM: ::core::ffi::c_int = 0x200000 as ::core::ffi::c_int;
pub const WINDOW_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINDOW_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINDOW_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINDOW_ZOOMED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const WINDOW_WASZOOMED: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const WINDOW_ALERTFLAGS: ::core::ffi::c_int = WINDOW_BELL | WINDOW_ACTIVITY | WINDOW_SILENCE;
pub const WINLINK_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINLINK_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINLINK_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINLINK_ALERTFLAGS: ::core::ffi::c_int =
    WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINLINK_VISITED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const PANE_STATUS_OFF: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const PANE_STATUS_TOP: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_STATUS_BOTTOM: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const PANE_STATUS_TOP_FLOATING: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const PANE_STATUS_BOTTOM_FLOATING: ::core::ffi::c_int = 4 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_MODAL: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_ALWAYS: ::core::ffi::c_int = 2 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_AUTOHIDE: ::core::ffi::c_int = 3 as ::core::ffi::c_int;
pub const PANE_SCROLLBARS_LEFT: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const LAYOUT_CELL_FLOATING: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const MOUSE_MASK_BUTTONS: ::core::ffi::c_int = 195 as ::core::ffi::c_int;
pub const MOUSE_MASK_DRAG: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
pub const MOUSE_BUTTON_1: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_EXITED: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const CLIENT_FOCUSED: ::core::ffi::c_int = 0x8000 as ::core::ffi::c_int;
pub const CLIENT_UNATTACHEDFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const SPAWN_BEFORE: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const SPAWN_FULLSIZE: ::core::ffi::c_int = 0x20 as ::core::ffi::c_int;
pub const SPAWN_FLOATING: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
#[unsafe(no_mangle)]
pub static mut windows: windows = windows {
    rbh_root: ::core::ptr::null_mut::<window>(),
};
#[unsafe(no_mangle)]
pub static mut all_window_panes: window_pane_tree = window_pane_tree {
    rbh_root: ::core::ptr::null_mut::<window_pane>(),
};

static mut WINDOWS: BTreeMap<WindowId, *mut window> = BTreeMap::new();
static mut ALL_WINDOW_PANES: BTreeMap<PaneId, *mut window_pane> = BTreeMap::new();
static mut WINLINK_TREES: BTreeMap<usize, BTreeMap<::core::ffi::c_int, *mut winlink>> =
    BTreeMap::new();
static mut WINLINK_OWNER: BTreeMap<usize, usize> = BTreeMap::new();

#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlinks_empty(head: *mut winlinks) -> ::core::ffi::c_int {
    (*(&raw mut WINLINK_TREES))
        .get(&(head as usize))
        .is_none_or(|tree| tree.is_empty()) as ::core::ffi::c_int
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlinks_move(dst: *mut winlinks, src: *mut winlinks) {
    let trees = &raw mut WINLINK_TREES;
    let owners = &raw mut WINLINK_OWNER;
    if let Some(tree) = (*trees).remove(&(src as usize)) {
        for ptr in tree.values() {
            (*owners).insert(*ptr as usize, dst as usize);
        }
        (*trees).insert(dst as usize, tree);
    } else {
        (*trees).remove(&(dst as usize));
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn windows_clear() {
    (*(&raw mut WINDOWS)).clear();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn all_window_panes_clear() {
    (*(&raw mut ALL_WINDOW_PANES)).clear();
}

static mut next_window_pane_id: u_int = 0;
static mut next_window_id: u_int = 0;
static mut next_active_point: u_int = 0;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn windows_RB_REMOVE(
    mut head: *mut windows,
    mut elm: *mut window,
) -> *mut window {
    let _ = (*(&raw mut WINDOWS)).remove(&(*elm).id);
    let _ = head;
    return elm;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn windows_RB_PREV(mut elm: *mut window) -> *mut window {
    return (*(&raw mut WINDOWS))
        .range(..(*elm).id)
        .next_back()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn windows_RB_MINMAX(
    mut _head: *mut windows,
    mut val: ::core::ffi::c_int,
) -> *mut window {
    let ptr = if val < 0 as ::core::ffi::c_int {
        (*(&raw mut WINDOWS)).values().next()
    } else {
        (*(&raw mut WINDOWS)).values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn windows_RB_NEXT(mut elm: *mut window) -> *mut window {
    return (*(&raw mut WINDOWS))
        .range((Bound::Excluded((*elm).id), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn windows_RB_NFIND(
    mut _head: *mut windows,
    mut elm: *mut window,
) -> *mut window {
    return (*(&raw mut WINDOWS))
        .range((*elm).id..)
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn windows_RB_FIND(
    mut _head: *mut windows,
    mut elm: *mut window,
) -> *mut window {
    return (*(&raw mut WINDOWS))
        .get(&(*elm).id)
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn windows_RB_INSERT(
    mut head: *mut windows,
    mut elm: *mut window,
) -> *mut window {
    match (*(&raw mut WINDOWS)).entry((*elm).id) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    let _ = head;
    return ::core::ptr::null_mut::<window>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlinks_RB_NFIND(
    mut head: *mut winlinks,
    mut elm: *mut winlink,
) -> *mut winlink {
    return (*(&raw mut WINLINK_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.range((*elm).idx..).next().map(|(_, ptr)| *ptr))
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlinks_RB_NEXT(mut elm: *mut winlink) -> *mut winlink {
    let Some(head) = (*(&raw mut WINLINK_OWNER)).get(&(elm as usize)).copied() else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut WINLINK_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded((*elm).idx), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlinks_RB_PREV(mut elm: *mut winlink) -> *mut winlink {
    let Some(head) = (*(&raw mut WINLINK_OWNER)).get(&(elm as usize)).copied() else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut WINLINK_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range(..(*elm).idx)
        .next_back()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlinks_RB_MINMAX(
    mut head: *mut winlinks,
    mut val: ::core::ffi::c_int,
) -> *mut winlink {
    let Some(tree) = (*(&raw mut WINLINK_TREES)).get(&(head as usize)) else {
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
pub unsafe extern "C" fn winlinks_RB_REMOVE(
    mut head: *mut winlinks,
    mut elm: *mut winlink,
) -> *mut winlink {
    (*(&raw mut WINLINK_OWNER)).remove(&(elm as usize));
    let trees = &raw mut WINLINK_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&(*elm).idx);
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
pub unsafe extern "C" fn winlinks_RB_FIND(
    mut head: *mut winlinks,
    mut elm: *mut winlink,
) -> *mut winlink {
    return (*(&raw mut WINLINK_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&(*elm).idx))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlinks_RB_INSERT(
    mut head: *mut winlinks,
    mut elm: *mut winlink,
) -> *mut winlink {
    let tree = (*(&raw mut WINLINK_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry((*elm).idx) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut WINLINK_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<winlink>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_tree_RB_REMOVE(
    mut head: *mut window_pane_tree,
    mut elm: *mut window_pane,
) -> *mut window_pane {
    let _ = (*(&raw mut ALL_WINDOW_PANES)).remove(&(*elm).id);
    let _ = head;
    return elm;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_tree_RB_INSERT(
    mut head: *mut window_pane_tree,
    mut elm: *mut window_pane,
) -> *mut window_pane {
    match (*(&raw mut ALL_WINDOW_PANES)).entry((*elm).id) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    let _ = head;
    return ::core::ptr::null_mut::<window_pane>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_tree_RB_FIND(
    mut _head: *mut window_pane_tree,
    mut elm: *mut window_pane,
) -> *mut window_pane {
    return (*(&raw mut ALL_WINDOW_PANES))
        .get(&(*elm).id)
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_tree_RB_NFIND(
    mut _head: *mut window_pane_tree,
    mut elm: *mut window_pane,
) -> *mut window_pane {
    return (*(&raw mut ALL_WINDOW_PANES))
        .range((*elm).id..)
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_tree_RB_MINMAX(
    mut _head: *mut window_pane_tree,
    mut val: ::core::ffi::c_int,
) -> *mut window_pane {
    let ptr = if val < 0 as ::core::ffi::c_int {
        (*(&raw mut ALL_WINDOW_PANES)).values().next()
    } else {
        (*(&raw mut ALL_WINDOW_PANES)).values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_tree_RB_PREV(mut elm: *mut window_pane) -> *mut window_pane {
    return (*(&raw mut ALL_WINDOW_PANES))
        .range(..(*elm).id)
        .next_back()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_tree_RB_NEXT(mut elm: *mut window_pane) -> *mut window_pane {
    return (*(&raw mut ALL_WINDOW_PANES))
        .range((Bound::Excluded((*elm).id), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_cmp(
    mut w1: *mut window,
    mut w2: *mut window,
) -> ::core::ffi::c_int {
    return (*w1).id.get().wrapping_sub((*w2).id.get()) as ::core::ffi::c_int;
}
unsafe extern "C" fn window_fire_renamed(
    mut w: *mut window,
    mut old_name: *const ::core::ffi::c_char,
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
    cmd_find_from_window(&raw mut fs, w, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, w);
    event_payload_set_string(
        ep,
        b"old_name\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        old_name,
    );
    event_payload_set_string(
        ep,
        b"new_name\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).name,
    );
    events_fire(
        b"window-renamed\0".as_ptr() as *const ::core::ffi::c_char,
        ep,
    );
}
unsafe extern "C" fn window_fire_pane_changed(
    mut w: *mut window,
    mut wp: *mut window_pane,
    mut lastwp: *mut window_pane,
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
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, w);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    event_payload_set_pane(ep, b"new_pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    if !lastwp.is_null() {
        event_payload_set_pane(
            ep,
            b"old_pane\0".as_ptr() as *const ::core::ffi::c_char,
            lastwp,
        );
    }
    events_fire(
        b"window-pane-changed\0".as_ptr() as *const ::core::ffi::c_char,
        ep,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_fire_pane_moved(
    mut wp: *mut window_pane,
    mut old_w: *mut window,
    mut old_idx: ::core::ffi::c_int,
    mut new_w: *mut window,
    mut new_idx: ::core::ffi::c_int,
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
        new_w,
    );
    event_payload_set_window(
        ep,
        b"old_window\0".as_ptr() as *const ::core::ffi::c_char,
        old_w,
    );
    event_payload_set_window(
        ep,
        b"new_window\0".as_ptr() as *const ::core::ffi::c_char,
        new_w,
    );
    if old_idx != -1 as ::core::ffi::c_int {
        event_payload_set_int(
            ep,
            b"old_window_index\0".as_ptr() as *const ::core::ffi::c_char,
            old_idx,
        );
    }
    if new_idx != -1 as ::core::ffi::c_int {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            new_idx,
        );
        event_payload_set_int(
            ep,
            b"new_window_index\0".as_ptr() as *const ::core::ffi::c_char,
            new_idx,
        );
    }
    events_fire(b"pane-moved\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
unsafe extern "C" fn window_fire_pane_mode_changed(
    mut name: *const ::core::ffi::c_char,
    mut wp: *mut window_pane,
    mut previous: *const ::core::ffi::c_char,
    mut current: *const ::core::ffi::c_char,
    mut entered: ::core::ffi::c_int,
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
    if !current.is_null() {
        event_payload_set_string(
            ep,
            b"current_mode\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            current,
        );
    }
    if !previous.is_null() {
        event_payload_set_string(
            ep,
            b"previous_mode\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            previous,
        );
    }
    event_payload_set_int(
        ep,
        b"mode_entered\0".as_ptr() as *const ::core::ffi::c_char,
        entered,
    );
    events_fire(name, ep);
}
unsafe extern "C" fn window_fire_pane_prompt(
    mut name: *const ::core::ffi::c_char,
    mut wp: *mut window_pane,
    mut r#type: prompt_type,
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
    let mut type_string: *const ::core::ffi::c_char = prompt_type_string(r#type);
    ep = event_payload_create();
    cmd_find_from_pane(&raw mut fs, wp, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).window,
    );
    event_payload_set_string(
        ep,
        b"prompt_type\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        type_string,
    );
    events_fire(name, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_cmp(
    mut wl1: *mut winlink,
    mut wl2: *mut winlink,
) -> ::core::ffi::c_int {
    return (*wl1).idx - (*wl2).idx;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_cmp(
    mut wp1: *mut window_pane,
    mut wp2: *mut window_pane,
) -> ::core::ffi::c_int {
    return (*wp1).id.get().wrapping_sub((*wp2).id.get()) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_find_by_window(
    mut wwl: *mut winlinks,
    mut w: *mut window,
) -> *mut winlink {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    wl = winlinks_RB_MINMAX(wwl, RB_NEGINF);
    while !wl.is_null() {
        if (*wl).window == w {
            return wl;
        }
        wl = winlinks_RB_NEXT(wl);
    }
    return ::core::ptr::null_mut::<winlink>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_find_by_index(
    mut wwl: *mut winlinks,
    mut idx: ::core::ffi::c_int,
) -> *mut winlink {
    let mut wl: winlink = winlink {
        idx: 0,
        session: ::core::ptr::null_mut::<session>(),
        window_key: None,
        window: ::core::ptr::null_mut::<window>(),
        flags: 0,
        entry: C2Rust_Unnamed_19 {
            rbe_left: ::core::ptr::null_mut::<winlink>(),
            rbe_right: ::core::ptr::null_mut::<winlink>(),
            rbe_parent: ::core::ptr::null_mut::<winlink>(),
            rbe_color: 0,
        },
        wentry: C2Rust_Unnamed_18 {
            tqe_next: ::core::ptr::null_mut::<winlink>(),
            tqe_prev: ::core::ptr::null_mut::<*mut winlink>(),
        },
        sentry: C2Rust_Unnamed_17 {
            tqe_next: ::core::ptr::null_mut::<winlink>(),
            tqe_prev: ::core::ptr::null_mut::<*mut winlink>(),
        },
    };
    if idx < 0 as ::core::ffi::c_int {
        fatalx(b"bad index\0".as_ptr() as *const ::core::ffi::c_char);
    }
    wl.idx = idx;
    return winlinks_RB_FIND(wwl, &raw mut wl);
}
pub unsafe fn winlink_find_by_window_id(mut wwl: *mut winlinks, id: WindowId) -> *mut winlink {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    wl = winlinks_RB_MINMAX(wwl, RB_NEGINF);
    while !wl.is_null() {
        if (*(*wl).window).id == id {
            return wl;
        }
        wl = winlinks_RB_NEXT(wl);
    }
    return ::core::ptr::null_mut::<winlink>();
}
unsafe extern "C" fn winlink_next_index(
    mut wwl: *mut winlinks,
    mut idx: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut i: ::core::ffi::c_int = 0;
    i = idx;
    loop {
        if winlink_find_by_index(wwl, i).is_null() {
            return i;
        }
        if i == INT_MAX {
            i = 0 as ::core::ffi::c_int;
        } else {
            i += 1;
        }
        if i == idx {
            break;
        }
    }
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_count(mut wwl: *mut winlinks) -> u_int {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut n: u_int = 0;
    n = 0 as u_int;
    wl = winlinks_RB_MINMAX(wwl, RB_NEGINF);
    while !wl.is_null() {
        n = n.wrapping_add(1);
        wl = winlinks_RB_NEXT(wl);
    }
    return n;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_add(
    mut wwl: *mut winlinks,
    mut idx: ::core::ffi::c_int,
) -> *mut winlink {
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    if idx < 0 as ::core::ffi::c_int {
        idx = winlink_next_index(wwl, -idx - 1 as ::core::ffi::c_int);
        if idx == -1 as ::core::ffi::c_int {
            return ::core::ptr::null_mut::<winlink>();
        }
    } else if !winlink_find_by_index(wwl, idx).is_null() {
        return ::core::ptr::null_mut::<winlink>();
    }
    wl = Box::into_raw(Box::new(::core::mem::zeroed::<winlink>()));
    (*wl).idx = idx;
    winlinks_RB_INSERT(wwl, wl);
    return wl;
}

unsafe fn window_model_for_key(w: *mut window, key: WindowKey) -> ModelHandle {
    if (*w).key != Some(key) {
        fatalx(b"window key mismatch\0".as_ptr() as *const ::core::ffi::c_char);
    }
    let model = (*w)
        .model
        .expect("registered window must have a model owner");
    let registered = model.with_registry(|registry| {
        registry
            .window(key)
            .is_some_and(|registered| ::core::ptr::eq(registered as *const window, w.cast_const()))
    });
    if !registered {
        fatalx(b"window is not registered with its model owner\0".as_ptr()
            as *const ::core::ffi::c_char);
    }
    model
}

unsafe fn winlink_current_window_key(wl: *mut winlink) -> WindowKey {
    let w = (*wl).window;
    let key = (*wl)
        .window_key
        .expect("registered winlink must have a window key");
    let _ = window_model_for_key(w, key);
    key
}

unsafe fn window_retain_link(w: *mut window, key: WindowKey) {
    let model = window_model_for_key(w, key);
    let retained = model.with_registry(|registry| registry.retain_window_link(key).is_ok());
    if !retained {
        fatalx(b"failed to retain window link\0".as_ptr() as *const ::core::ffi::c_char);
    }
}

unsafe fn window_release_link(w: *mut window, key: WindowKey, from: *const ::core::ffi::c_char) {
    let model = window_model_for_key(w, key);
    if window_reference_count(w) == 1 {
        events_fire_window(b"window-closed\0".as_ptr() as *const ::core::ffi::c_char, w);
    }
    let remaining = model.with_registry(|registry| {
        if registry.release_window_link(key).is_err() {
            return None;
        }
        registry
            .window_usage(key)
            .and_then(|usage| usage.links.checked_add(usage.pins))
    });
    let Some(remaining) = remaining else {
        fatalx(b"failed to release window link\0".as_ptr() as *const ::core::ffi::c_char);
    };
    log_debug(
        b"%s: @%u %s, now %zu\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_release_link\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        from,
        remaining,
    );
    if remaining == 0 {
        window_destroy(w);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_set_window(mut wl: *mut winlink, mut w: *mut window) {
    let key = (*w).key.expect("registered window must have a key");
    if (*wl).window == w {
        let _ = winlink_current_window_key(wl);
        return;
    }
    if !(*wl).window.is_null() {
        let old_key = winlink_current_window_key(wl);
        if !(*wl).wentry.tqe_next.is_null() {
            (*(*wl).wentry.tqe_next).wentry.tqe_prev = (*wl).wentry.tqe_prev;
        } else {
            (*(*wl).window).winlinks.tqh_last = (*wl).wentry.tqe_prev as *mut *mut winlink;
        }
        *(*wl).wentry.tqe_prev = (*wl).wentry.tqe_next;
        window_release_link(
            (*wl).window,
            old_key,
            b"winlink_set_window\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    (*wl).wentry.tqe_next = ::core::ptr::null_mut::<winlink>();
    (*wl).wentry.tqe_prev = (*w).winlinks.tqh_last as *mut *mut winlink;
    *(*w).winlinks.tqh_last = wl as *mut winlink;
    (*w).winlinks.tqh_last = &raw mut (*wl).wentry.tqe_next as *mut *mut winlink;
    (*wl).window_key = Some(key);
    (*wl).window = w;
    window_retain_link(w, key);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_remove(mut wwl: *mut winlinks, mut wl: *mut winlink) {
    let mut w: *mut window = (*wl).window;
    if !w.is_null() {
        let key = winlink_current_window_key(wl);
        if !(*wl).wentry.tqe_next.is_null() {
            (*(*wl).wentry.tqe_next).wentry.tqe_prev = (*wl).wentry.tqe_prev;
        } else {
            (*w).winlinks.tqh_last = (*wl).wentry.tqe_prev as *mut *mut winlink;
        }
        *(*wl).wentry.tqe_prev = (*wl).wentry.tqe_next;
        window_release_link(
            w,
            key,
            b"winlink_remove\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    winlinks_RB_REMOVE(wwl, wl);
    drop(Box::from_raw(wl));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_next(mut wl: *mut winlink) -> *mut winlink {
    return winlinks_RB_NEXT(wl);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_previous(mut wl: *mut winlink) -> *mut winlink {
    return winlinks_RB_PREV(wl);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_next_by_number(
    mut wl: *mut winlink,
    mut s: *mut session,
    mut n: ::core::ffi::c_int,
) -> *mut winlink {
    while n > 0 as ::core::ffi::c_int {
        wl = winlinks_RB_NEXT(wl);
        if wl.is_null() {
            wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
        }
        n -= 1;
    }
    return wl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_previous_by_number(
    mut wl: *mut winlink,
    mut s: *mut session,
    mut n: ::core::ffi::c_int,
) -> *mut winlink {
    while n > 0 as ::core::ffi::c_int {
        wl = winlinks_RB_PREV(wl);
        if wl.is_null() {
            wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_INF);
        }
        n -= 1;
    }
    return wl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_stack_push(mut stack: *mut winlink_stack, mut wl: *mut winlink) {
    if wl.is_null() {
        return;
    }
    winlink_stack_remove(stack, wl);
    (*wl).sentry.tqe_next = (*stack).tqh_first;
    if !(*wl).sentry.tqe_next.is_null() {
        (*(*stack).tqh_first).sentry.tqe_prev = &raw mut (*wl).sentry.tqe_next;
    } else {
        (*stack).tqh_last = &raw mut (*wl).sentry.tqe_next;
    }
    (*stack).tqh_first = wl;
    (*wl).sentry.tqe_prev = &raw mut (*stack).tqh_first;
    (*wl).flags |= WINLINK_VISITED;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_stack_remove(mut stack: *mut winlink_stack, mut wl: *mut winlink) {
    if !wl.is_null() && (*wl).flags & WINLINK_VISITED != 0 {
        if !(*wl).sentry.tqe_next.is_null() {
            (*(*wl).sentry.tqe_next).sentry.tqe_prev = (*wl).sentry.tqe_prev;
        } else {
            (*stack).tqh_last = (*wl).sentry.tqe_prev;
        }
        *(*wl).sentry.tqe_prev = (*wl).sentry.tqe_next;
        (*wl).flags &= !WINLINK_VISITED;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_find_by_id_str(mut s: *const ::core::ffi::c_char) -> *mut window {
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut id = WindowId::new(0);
    if *s as ::core::ffi::c_int != '@' as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<window>();
    }
    id = WindowId::new(strtonum(
        s.offset(1 as ::core::ffi::c_int as isize),
        0 as ::core::ffi::c_longlong,
        UINT_MAX as ::core::ffi::c_longlong,
        &raw mut errstr,
    ) as u_int);
    if !errstr.is_null() {
        return ::core::ptr::null_mut::<window>();
    }
    return window_find_by_id(id);
}
pub unsafe fn window_find_by_id(id: WindowId) -> *mut window {
    let mut w: window = window {
        id: WindowId::new(0),
        model: None,
        key: None,
        pending_lifecycle: ::core::ptr::null_mut(),
        latest: ::core::ptr::null_mut::<::core::ffi::c_void>(),
        name: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        name_deadline_order: None,
        name_time: timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        silence_deadline_order: None,
        offset_deadline_order: None,
        activity_time: timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        creation_time: timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        active: ::core::ptr::null_mut::<window_pane>(),
        modal: ::core::ptr::null_mut::<window_pane>(),
        modal_last: ::core::ptr::null_mut::<window_pane>(),
        was_zoomed: ::core::ptr::null_mut::<window_pane>(),
        last_panes: window_panes {
            tqh_first: ::core::ptr::null_mut::<window_pane>(),
            tqh_last: ::core::ptr::null_mut::<*mut window_pane>(),
        },
        z_index: window_panes {
            tqh_first: ::core::ptr::null_mut::<window_pane>(),
            tqh_last: ::core::ptr::null_mut::<*mut window_pane>(),
        },
        panes: window_panes {
            tqh_first: ::core::ptr::null_mut::<window_pane>(),
            tqh_last: ::core::ptr::null_mut::<*mut window_pane>(),
        },
        lastlayout: 0,
        layout_root: ::core::ptr::null_mut::<layout_cell>(),
        saved_layout_root: ::core::ptr::null_mut::<layout_cell>(),
        old_layout: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        sx: 0,
        sy: 0,
        manual_sx: 0,
        manual_sy: 0,
        xpixel: 0,
        ypixel: 0,
        new_sx: 0,
        new_sy: 0,
        new_xpixel: 0,
        new_ypixel: 0,
        redraw_scene_generation: 0,
        menu: ::core::ptr::null_mut::<menu_data>(),
        menu_last_px: 0,
        menu_last_py: 0,
        last_new_pane_x: 0,
        last_new_pane_y: 0,
        sb: 0,
        sb_pos: 0,
        inside_cell: grid_cell {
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
        },
        outside_cell: grid_cell {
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
        },
        flags: 0,
        alerts_queued: 0,
        alerts_entry: C2Rust_Unnamed_22 {
            tqe_next: ::core::ptr::null_mut::<window>(),
            tqe_prev: ::core::ptr::null_mut::<*mut window>(),
        },
        options: ::core::ptr::null_mut::<options>(),
        winlinks: C2Rust_Unnamed_21 {
            tqh_first: ::core::ptr::null_mut::<winlink>(),
            tqh_last: ::core::ptr::null_mut::<*mut winlink>(),
        },
        entry: C2Rust_Unnamed_20 {
            rbe_left: ::core::ptr::null_mut::<window>(),
            rbe_right: ::core::ptr::null_mut::<window>(),
            rbe_parent: ::core::ptr::null_mut::<window>(),
            rbe_color: 0,
        },
    };
    w.id = id;
    return windows_RB_FIND(&raw mut windows, &raw mut w);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_update_activity(mut w: *mut window) {
    gettimeofday(&raw mut (*w).activity_time, NULL);
    alerts_queue(w, WINDOW_ACTIVITY);
}
pub unsafe fn window_create(
    model: ModelHandle,
    mut sx: u_int,
    mut sy: u_int,
    mut xpixel: u_int,
    mut ypixel: u_int,
) -> *mut window {
    if xpixel == 0 as u_int {
        xpixel = DEFAULT_XPIXEL as u_int;
    }
    if ypixel == 0 as u_int {
        ypixel = DEFAULT_YPIXEL as u_int;
    }
    let mut root = Box::<window>::new_uninit();
    root.as_mut_ptr().write_bytes(0, 1);
    let mut root = root.assume_init();
    let w = Box::as_mut(&mut root) as *mut window;
    (*w).model = Some(model);
    (*w).pending_lifecycle = ::core::ptr::null_mut();
    let c2rust_fresh0 = next_window_id;
    next_window_id = next_window_id.wrapping_add(1);
    (*w).id = WindowId::new(c2rust_fresh0);
    let key = model.with_registry(|registry| registry.try_insert_window(root));
    let key = match key {
        Ok(key) => key,
        Err(_) => fatalx(b"failed to register window\0".as_ptr() as *const ::core::ffi::c_char),
    };
    (*w).key = Some(key);
    (*w).silence_deadline_order = Some(allocate_owner_deadline_order(model));
    (*w).name_deadline_order = Some(allocate_owner_deadline_order(model));
    (*w).offset_deadline_order = Some(allocate_owner_deadline_order(model));
    (*w).name = xstrdup(b"\0".as_ptr() as *const ::core::ffi::c_char);
    (*w).flags = 0 as ::core::ffi::c_int;
    (*w).panes.tqh_first = ::core::ptr::null_mut::<window_pane>();
    (*w).panes.tqh_last = &raw mut (*w).panes.tqh_first;
    (*w).z_index.tqh_first = ::core::ptr::null_mut::<window_pane>();
    (*w).z_index.tqh_last = &raw mut (*w).z_index.tqh_first;
    (*w).last_panes.tqh_first = ::core::ptr::null_mut::<window_pane>();
    (*w).last_panes.tqh_last = &raw mut (*w).last_panes.tqh_first;
    (*w).active = ::core::ptr::null_mut::<window_pane>();
    (*w).lastlayout = -1 as ::core::ffi::c_int;
    (*w).layout_root = ::core::ptr::null_mut::<layout_cell>();
    (*w).sx = sx;
    (*w).sy = sy;
    (*w).manual_sx = sx;
    (*w).manual_sy = sy;
    (*w).xpixel = xpixel;
    (*w).ypixel = ypixel;
    (*w).options = options_create(global_w_options);
    (*w).sb = options_get_number(
        (*w).options,
        b"pane-scrollbars\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    (*w).sb_pos = options_get_number(
        (*w).options,
        b"pane-scrollbars-position\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    (*w).winlinks.tqh_first = ::core::ptr::null_mut::<winlink>();
    (*w).winlinks.tqh_last = &raw mut (*w).winlinks.tqh_first;
    windows_RB_INSERT(&raw mut windows, w);
    if gettimeofday(&raw mut (*w).creation_time, NULL) != 0 as ::core::ffi::c_int {
        fatal(b"gettimeofday failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    window_update_activity(w);
    log_debug(
        b"%s: @%u create %ux%u (%ux%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_create\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        sx,
        sy,
        (*w).xpixel,
        (*w).ypixel,
    );
    return w;
}
unsafe extern "C" fn window_destroy(mut w: *mut window) {
    let model = (*w)
        .model
        .expect("registered window must have a model owner");
    let key = (*w).key.expect("registered window must have a key");
    if !(*w).pending_lifecycle.is_null() {
        fatalx(
            b"destroying window with pending lifecycle\0"
                .as_ptr()
                .cast(),
        );
    }
    log_debug(
        b"window @%u destroyed (%d references)\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        window_reference_count(w),
    );
    window_unzoom(w, 0 as ::core::ffi::c_int);
    windows_RB_REMOVE(&raw mut windows, w);
    layout_free_cell((*w).layout_root, 0 as ::core::ffi::c_int);
    layout_free_cell((*w).saved_layout_root, 0 as ::core::ffi::c_int);
    free((*w).old_layout as *mut ::core::ffi::c_void);
    menu_destroy(w);
    window_destroy_panes(w);
    model.remove_deadline_owner(DeadlineOwner::Window(key));
    options_free((*w).options);
    free((*w).name as *mut ::core::ffi::c_void);
    let removed = model.with_registry(|registry| registry.remove_window(key));
    let root = match removed {
        Ok(root) => root,
        Err(_) => fatalx(b"failed to remove window root\0".as_ptr() as *const ::core::ffi::c_char),
    };
    if !::core::ptr::eq(Box::as_ref(&root) as *const window, w.cast_const()) {
        fatalx(b"window root pointer mismatch\0".as_ptr() as *const ::core::ffi::c_char);
    }
    drop(root);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_destroy_ready(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    let mut n: ::core::ffi::c_int = 0;
    #[cfg(soma_internal_resource_probe)]
    if (*wp).pipe_fd != -1 as ::core::ffi::c_int {
        crate::runtime::probe::observe_pipe_queue(
            (*wp).id.get(),
            "destroy_ready",
            window_pane_pipe_queue(wp),
        );
    }
    if (*wp).pipe_fd != -1 as ::core::ffi::c_int && window_pane_pipe_queue(wp) != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if ioctl((*wp).fd, FIONREAD as ::core::ffi::c_ulong, &raw mut n) != -1 as ::core::ffi::c_int
        && n > 0 as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    if !(*wp).flags & PANE_EXITED != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if !(*wp).wait_item.is_null() && !(*wp).flags & PANE_STATUSREADY != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if !(*wp).editor.is_null() && !(*wp).flags & PANE_STATUSREADY != 0 {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_add_ref(mut w: *mut window, mut from: *const ::core::ffi::c_char) {
    let key = (*w).key.expect("registered window must have a key");
    let model = window_model_for_key(w, key);
    let pinned = model.with_registry(|registry| registry.pin_window(key).is_ok());
    if !pinned {
        fatalx(b"failed to pin window\0".as_ptr() as *const ::core::ffi::c_char);
    }
    let references = window_reference_count(w);
    log_debug(
        b"%s: @%u %s, now %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_add_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        from,
        references,
    );
}

pub(crate) unsafe fn window_reference_count(w: *mut window) -> u_int {
    let key = (*w).key.expect("registered window must have a key");
    let model = window_model_for_key(w, key);
    let references = model.with_registry(|registry| {
        registry
            .window_usage(key)
            .and_then(|usage| usage.links.checked_add(usage.pins))
    });
    let Some(references) = references.and_then(|count| u_int::try_from(count).ok()) else {
        fatalx(b"invalid window reference count\0".as_ptr() as *const ::core::ffi::c_char);
    };
    references
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_remove_ref(
    mut w: *mut window,
    mut from: *const ::core::ffi::c_char,
) {
    let key = (*w).key.expect("registered window must have a key");
    let model = window_model_for_key(w, key);
    if window_reference_count(w) == 1 as u_int {
        events_fire_window(b"window-closed\0".as_ptr() as *const ::core::ffi::c_char, w);
    }
    let remaining = model.with_registry(|registry| {
        if registry.unpin_window(key).is_err() {
            return None;
        }
        registry
            .window_usage(key)
            .and_then(|usage| usage.links.checked_add(usage.pins))
    });
    let Some(remaining) = remaining else {
        fatalx(b"failed to unpin window\0".as_ptr() as *const ::core::ffi::c_char);
    };
    log_debug(
        b"%s: @%u %s, now %zu\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_remove_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        from,
        remaining,
    );
    if remaining == 0 {
        window_destroy(w);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_add_ref(
    mut wp: *mut window_pane,
    mut from: *const ::core::ffi::c_char,
) {
    (*wp).references += 1;
    log_debug(
        b"%s: %%%u %s, now %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pane_add_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
        from,
        (*wp).references,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_remove_ref(
    mut wp: *mut window_pane,
    mut from: *const ::core::ffi::c_char,
) {
    (*wp).references -= 1;
    log_debug(
        b"%s: %%%u %s, now %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pane_remove_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
        from,
        (*wp).references,
    );
    if (*wp).references == 0 as ::core::ffi::c_int {
        window_pane_free(wp);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_set_name(
    mut w: *mut window,
    mut new_name: *const ::core::ffi::c_char,
    mut untrusted: ::core::ffi::c_int,
) {
    let mut last: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut name: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    name = clean_name(new_name, untrusted);
    if !name.is_null() {
        last = xstrdup((*w).name);
        free((*w).name as *mut ::core::ffi::c_void);
        (*w).name = name;
        window_fire_renamed(w, last);
        free(last as *mut ::core::ffi::c_void);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_resize(
    mut w: *mut window,
    mut sx: u_int,
    mut sy: u_int,
    mut xpixel: ::core::ffi::c_int,
    mut ypixel: ::core::ffi::c_int,
) {
    if xpixel == 0 as ::core::ffi::c_int {
        xpixel = DEFAULT_XPIXEL;
    }
    if ypixel == 0 as ::core::ffi::c_int {
        ypixel = DEFAULT_YPIXEL;
    }
    log_debug(
        b"%s: @%u resize %ux%u (%ux%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_resize\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        sx,
        sy,
        if xpixel == -1 as ::core::ffi::c_int {
            (*w).xpixel
        } else {
            xpixel as u_int
        },
        if ypixel == -1 as ::core::ffi::c_int {
            (*w).ypixel
        } else {
            ypixel as u_int
        },
    );
    (*w).sx = sx;
    (*w).sy = sy;
    if !(*w).menu.is_null() {
        menu_resize((*w).menu, w);
        server_redraw_window(w);
    }
    if xpixel != -1 as ::core::ffi::c_int {
        (*w).xpixel = xpixel as u_int;
    }
    if ypixel != -1 as ::core::ffi::c_int {
        (*w).ypixel = ypixel as u_int;
    }
    redraw_invalidate_scene(w);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_send_resize(
    mut wp: *mut window_pane,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut w: *mut window = (*wp).window;
    let mut ws: winsize = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    if (*wp).fd == -1 as ::core::ffi::c_int {
        return;
    }
    log_debug(
        b"%s: %%%u resize to %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pane_send_resize\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
        sx,
        sy,
    );
    memset(
        &raw mut ws as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<winsize>(),
    );
    ws.ws_col = sx as ::core::ffi::c_ushort;
    ws.ws_row = sy as ::core::ffi::c_ushort;
    ws.ws_xpixel = (*w).xpixel.wrapping_mul(ws.ws_col as u_int) as ::core::ffi::c_ushort;
    ws.ws_ypixel = (*w).ypixel.wrapping_mul(ws.ws_row as u_int) as ::core::ffi::c_ushort;
    if ioctl((*wp).fd, TIOCSWINSZ as ::core::ffi::c_ulong, &raw mut ws) == -1 as ::core::ffi::c_int
    {
        fatal(b"ioctl failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_has_floating_panes(mut w: *mut window) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if window_pane_is_floating(wp) != 0 {
            return 1 as ::core::ffi::c_int;
        }
        wp = (*wp).entry.tqe_next;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_has_pane(
    mut w: *mut window,
    mut wp: *mut window_pane,
) -> ::core::ffi::c_int {
    let mut wp1: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    wp1 = (*w).panes.tqh_first;
    while !wp1.is_null() {
        if wp1 == wp {
            return 1 as ::core::ffi::c_int;
        }
        wp1 = (*wp1).entry.tqe_next;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_contains(
    mut wp: *mut window_pane,
    mut x: u_int,
    mut y: u_int,
) -> ::core::ffi::c_int {
    let mut xoff: ::core::ffi::c_int = 0;
    let mut yoff: ::core::ffi::c_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if window_pane_is_visible(wp) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
    if window_pane_is_floating(wp) == 0 {
        if (x as ::core::ffi::c_int) < xoff || x > (xoff as u_int).wrapping_add(sx) {
            return 0 as ::core::ffi::c_int;
        }
        if (y as ::core::ffi::c_int) < yoff || y > (yoff as u_int).wrapping_add(sy) {
            return 0 as ::core::ffi::c_int;
        }
    } else if window_pane_get_pane_lines(wp).0 == pane_lines::PANE_LINES_NONE.0 {
        if (x as ::core::ffi::c_int) < xoff
            || x as ::core::ffi::c_int >= xoff + sx as ::core::ffi::c_int
        {
            return 0 as ::core::ffi::c_int;
        }
        if (y as ::core::ffi::c_int) < yoff
            || y as ::core::ffi::c_int >= yoff + sy as ::core::ffi::c_int
        {
            return 0 as ::core::ffi::c_int;
        }
    } else {
        if (x as ::core::ffi::c_int) < xoff - 1 as ::core::ffi::c_int
            || x > (xoff as u_int).wrapping_add(sx)
        {
            return 0 as ::core::ffi::c_int;
        }
        if (y as ::core::ffi::c_int) < yoff - 1 as ::core::ffi::c_int
            || y > (yoff as u_int).wrapping_add(sy)
        {
            return 0 as ::core::ffi::c_int;
        }
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_update_focus(mut w: *mut window) {
    if !w.is_null() {
        log_debug(
            b"%s: @%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_update_focus\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id.get(),
        );
        window_pane_update_focus((*w).active);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_update_focus(mut wp: *mut window_pane) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut focused: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if !wp.is_null() && !(*wp).flags & PANE_EXITED != 0 {
        if wp != (*(*wp).window).active {
            focused = 0 as ::core::ffi::c_int;
        } else {
            c = server_clients.tqh_first;
            while !c.is_null() {
                if !(*c).session.is_null()
                    && (*(*c).session).attached != 0 as u_int
                    && (*c).flags & CLIENT_FOCUSED as uint64_t != 0
                    && (*(*(*c).session).curw).window == (*wp).window
                    && (*c).overlay_draw.is_none()
                    && (*(*wp).window).menu.is_null()
                {
                    focused = 1 as ::core::ffi::c_int;
                    break;
                } else {
                    c = (*c).entry.tqe_next;
                }
            }
        }
        if focused == 0 && (*wp).flags & PANE_FOCUSED != 0 {
            log_debug(
                b"%s: %%%u focus out\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_update_focus\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp).id.get(),
            );
            if (*wp).base.mode & MODE_FOCUSON != 0 {
                window_pane_write(wp, b"\x1B[O");
            }
            events_fire_pane(
                b"pane-focus-out\0".as_ptr() as *const ::core::ffi::c_char,
                wp,
            );
            (*wp).flags &= !PANE_FOCUSED;
        } else if focused != 0 && !(*wp).flags & PANE_FOCUSED != 0 {
            log_debug(
                b"%s: %%%u focus in\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_update_focus\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp).id.get(),
            );
            if (*wp).base.mode & MODE_FOCUSON != 0 {
                window_pane_write(wp, b"\x1B[I");
            }
            events_fire_pane(
                b"pane-focus-in\0".as_ptr() as *const ::core::ffi::c_char,
                wp,
            );
            (*wp).flags |= PANE_FOCUSED;
        } else {
            log_debug(
                b"%s: %%%u focus unchanged\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_update_focus\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp).id.get(),
            );
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_set_active_pane(
    mut w: *mut window,
    mut wp: *mut window_pane,
    mut notify: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut lastwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    log_debug(
        b"%s: pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_set_active_pane\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
    );
    if wp == (*w).active {
        return 0 as ::core::ffi::c_int;
    }
    if !(*w).modal.is_null() && wp != (*w).modal {
        return 0 as ::core::ffi::c_int;
    }
    if (*w).flags & WINDOW_ZOOMED != 0 && window_pane_is_visible(wp) == 0 {
        window_unzoom(w, 1 as ::core::ffi::c_int);
    }
    lastwp = (*w).active;
    window_pane_stack_remove(&raw mut (*w).last_panes, wp);
    window_pane_stack_push(&raw mut (*w).last_panes, lastwp);
    (*w).active = wp;
    let c2rust_fresh1 = next_active_point;
    next_active_point = next_active_point.wrapping_add(1);
    (*(*w).active).active_point = c2rust_fresh1;
    (*(*w).active).flags |= PANE_CHANGED;
    if options_get_number(
        global_options,
        b"focus-events\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        window_pane_update_focus(lastwp);
        window_pane_update_focus((*w).active);
    }
    tty_update_window_offset(w);
    server_redraw_window(w);
    if notify != 0 {
        window_fire_pane_changed(w, (*w).active, lastwp);
    }
    return 1 as ::core::ffi::c_int;
}
unsafe extern "C" fn window_pane_get_palette(
    mut wp: *mut window_pane,
    mut c: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    if wp.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    return colour_palette_get(&raw mut (*wp).palette, c);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_redraw_active_switch(mut w: *mut window, mut wp: *mut window_pane) {
    let mut gc1: *mut grid_cell = ::core::ptr::null_mut::<grid_cell>();
    let mut gc2: *mut grid_cell = ::core::ptr::null_mut::<grid_cell>();
    let mut c1: ::core::ffi::c_int = 0;
    let mut c2: ::core::ffi::c_int = 0;
    if !(*w).modal.is_null() && wp != (*w).modal {
        return;
    }
    if wp == (*w).active {
        return;
    }
    loop {
        gc1 = &raw mut (*wp).cached_gc;
        gc2 = &raw mut (*wp).cached_active_gc;
        if grid_cells_look_equal(gc1, gc2) == 0 {
            (*wp).flags |= PANE_REDRAW;
        } else if (*wp).cached_dim != (*wp).cached_active_dim {
            (*wp).flags |= PANE_REDRAW;
        } else {
            c1 = window_pane_get_palette(wp, (*gc1).fg);
            c2 = window_pane_get_palette(wp, (*gc2).fg);
            if c1 != c2 {
                (*wp).flags |= PANE_REDRAW;
            } else {
                c1 = window_pane_get_palette(wp, (*gc1).bg);
                c2 = window_pane_get_palette(wp, (*gc2).bg);
                if c1 != c2 {
                    (*wp).flags |= PANE_REDRAW;
                }
            }
        }
        if wp == (*w).active {
            break;
        }
        if window_pane_is_floating(wp) != 0 {
            if !(*wp).zentry.tqe_next.is_null() {
                (*(*wp).zentry.tqe_next).zentry.tqe_prev = (*wp).zentry.tqe_prev;
            } else {
                (*w).z_index.tqh_last = (*wp).zentry.tqe_prev;
            }
            *(*wp).zentry.tqe_prev = (*wp).zentry.tqe_next;
            (*wp).zentry.tqe_next = (*w).z_index.tqh_first;
            if !(*wp).zentry.tqe_next.is_null() {
                (*(*w).z_index.tqh_first).zentry.tqe_prev = &raw mut (*wp).zentry.tqe_next;
            } else {
                (*w).z_index.tqh_last = &raw mut (*wp).zentry.tqe_next;
            }
            (*w).z_index.tqh_first = wp;
            (*wp).zentry.tqe_prev = &raw mut (*w).z_index.tqh_first;
            (*wp).flags |= PANE_REDRAW;
            redraw_invalidate_scene(w);
        }
        wp = (*w).active;
        if wp.is_null() {
            break;
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_get_active_at(
    mut w: *mut window,
    mut x: u_int,
    mut y: u_int,
) -> *mut window_pane {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut pane_status: ::core::ffi::c_int = 0;
    let mut xoff: ::core::ffi::c_int = 0;
    let mut yoff: ::core::ffi::c_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    pane_status = window_get_pane_status(w);
    if !(*w).modal.is_null() {
        if window_pane_contains((*w).modal, x, y) != 0 {
            return (*w).modal;
        }
        return ::core::ptr::null_mut::<window_pane>();
    }
    if pane_status == PANE_STATUS_TOP {
        wp = (*w).z_index.tqh_first;
        while !wp.is_null() {
            if !(window_pane_is_visible(wp) == 0 || window_pane_is_floating(wp) != 0) {
                window_pane_full_size_offset(
                    wp,
                    &raw mut xoff,
                    &raw mut yoff,
                    &raw mut sx,
                    &raw mut sy,
                );
                if !((x as ::core::ffi::c_int) < xoff || x > (xoff as u_int).wrapping_add(sx)) {
                    if y as ::core::ffi::c_int == yoff - 1 as ::core::ffi::c_int {
                        return wp;
                    }
                }
            }
            wp = (*wp).zentry.tqe_next;
        }
    }
    wp = (*w).z_index.tqh_first;
    while !wp.is_null() {
        's_73: {
            if window_pane_is_visible(wp) != 0 {
                window_pane_full_size_offset(
                    wp,
                    &raw mut xoff,
                    &raw mut yoff,
                    &raw mut sx,
                    &raw mut sy,
                );
                if window_pane_is_floating(wp) == 0 {
                    if (x as ::core::ffi::c_int) < xoff || x > (xoff as u_int).wrapping_add(sx) {
                        break 's_73;
                    } else if pane_status == PANE_STATUS_TOP {
                        if (y as ::core::ffi::c_int) < yoff - 1 as ::core::ffi::c_int
                            || y > (yoff as u_int).wrapping_add(sy)
                        {
                            break 's_73;
                        }
                    } else if (y as ::core::ffi::c_int) < yoff
                        || y > (yoff as u_int).wrapping_add(sy)
                    {
                        break 's_73;
                    }
                } else if window_pane_get_pane_lines(wp).0 == pane_lines::PANE_LINES_NONE.0 {
                    if (x as ::core::ffi::c_int) < xoff
                        || x as ::core::ffi::c_int >= xoff + sx as ::core::ffi::c_int
                    {
                        break 's_73;
                    } else if (y as ::core::ffi::c_int) < yoff
                        || y as ::core::ffi::c_int >= yoff + sy as ::core::ffi::c_int
                    {
                        break 's_73;
                    }
                } else if (x as ::core::ffi::c_int) < xoff - 1 as ::core::ffi::c_int
                    || x > (xoff as u_int).wrapping_add(sx)
                {
                    break 's_73;
                } else if (y as ::core::ffi::c_int) < yoff - 1 as ::core::ffi::c_int
                    || y > (yoff as u_int).wrapping_add(sy)
                {
                    break 's_73;
                }
                return wp;
            }
        }
        wp = (*wp).zentry.tqe_next;
    }
    return ::core::ptr::null_mut::<window_pane>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_find_string(
    mut w: *mut window,
    mut s: *const ::core::ffi::c_char,
) -> *mut window_pane {
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut top: u_int = 0 as u_int;
    let mut bottom: u_int = (*w).sy.wrapping_sub(1 as u_int);
    let mut status: ::core::ffi::c_int = 0;
    x = (*w).sx.wrapping_div(2 as u_int);
    y = (*w).sy.wrapping_div(2 as u_int);
    status = window_get_pane_status(w);
    if status == PANE_STATUS_TOP {
        top = top.wrapping_add(1);
    } else if status == PANE_STATUS_BOTTOM {
        bottom = bottom.wrapping_sub(1);
    }
    if strcasecmp(s, b"top\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
        y = top;
    } else if strcasecmp(s, b"bottom\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        y = bottom;
    } else if strcasecmp(s, b"left\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        x = 0 as u_int;
    } else if strcasecmp(s, b"right\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        x = (*w).sx.wrapping_sub(1 as u_int);
    } else if strcasecmp(s, b"top-left\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        x = 0 as u_int;
        y = top;
    } else if strcasecmp(s, b"top-right\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        x = (*w).sx.wrapping_sub(1 as u_int);
        y = top;
    } else if strcasecmp(s, b"bottom-left\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        x = 0 as u_int;
        y = bottom;
    } else if strcasecmp(s, b"bottom-right\0".as_ptr() as *const ::core::ffi::c_char)
        == 0 as ::core::ffi::c_int
    {
        x = (*w).sx.wrapping_sub(1 as u_int);
        y = bottom;
    } else {
        return ::core::ptr::null_mut::<window_pane>();
    }
    return window_get_active_at(w, x, y);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_zoom(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    let mut w: *mut window = (*wp).window;
    let mut wp1: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lg: layout_geometry = layout_geometry {
        sx: 0,
        sy: 0,
        xoff: 0,
        yoff: 0,
    };
    if (*w).flags & WINDOW_ZOOMED != 0 {
        return -1 as ::core::ffi::c_int;
    }
    if window_count_panes(w, 1 as ::core::ffi::c_int) == 1 as u_int {
        return -1 as ::core::ffi::c_int;
    }
    if (*w).active != wp
        && ((*w).active.is_null()
            || !(*(*w).active).flags & PANE_FLOATOVERZOOM != 0
            || window_pane_is_floating((*w).active) == 0)
    {
        window_set_active_pane(w, wp, 1 as ::core::ffi::c_int);
    }
    (*wp).flags |= PANE_ZOOMED;
    wp1 = (*w).panes.tqh_first;
    while !wp1.is_null() {
        (*wp1).saved_layout_cell = (*wp1).layout_cell as *mut layout_cell;
        (*wp1).layout_cell = ::core::ptr::null_mut::<layout_cell>();
        wp1 = (*wp1).entry.tqe_next;
    }
    (*w).saved_layout_root = (*w).layout_root;
    layout_init(w, wp);
    wp1 = (*w).panes.tqh_first;
    while !wp1.is_null() {
        lc = (*wp1).saved_layout_cell as *mut layout_cell;
        if !(wp1 == wp
            || !(*wp1).flags & PANE_FLOATOVERZOOM != 0
            || lc.is_null()
            || !(*lc).flags & LAYOUT_CELL_FLOATING != 0)
        {
            memcpy(
                &raw mut lg as *mut ::core::ffi::c_void,
                &raw mut (*lc).g as *const ::core::ffi::c_void,
                ::core::mem::size_of::<layout_geometry>(),
            );
            lc = layout_floating_pane(w, wp, &raw mut lg);
            layout_assign_pane(lc, wp1, 0 as ::core::ffi::c_int);
        }
        wp1 = (*wp1).entry.tqe_next;
    }
    if (*(*wp).saved_layout_cell).flags & LAYOUT_CELL_FLOATING != 0 {
        if !(*wp).zentry.tqe_next.is_null() {
            (*(*wp).zentry.tqe_next).zentry.tqe_prev = (*wp).zentry.tqe_prev;
        } else {
            (*w).z_index.tqh_last = (*wp).zentry.tqe_prev;
        }
        *(*wp).zentry.tqe_prev = (*wp).zentry.tqe_next;
        (*wp).zentry.tqe_next = ::core::ptr::null_mut::<window_pane>();
        (*wp).zentry.tqe_prev = (*w).z_index.tqh_last;
        *(*w).z_index.tqh_last = wp;
        (*w).z_index.tqh_last = &raw mut (*wp).zentry.tqe_next;
    }
    (*w).flags |= WINDOW_ZOOMED;
    events_fire_window(b"window-zoomed\0".as_ptr() as *const ::core::ffi::c_char, w);
    events_fire_window(
        b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
        w,
    );
    redraw_invalidate_scene(w);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_unzoom(
    mut w: *mut window,
    mut notify: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut zoomed: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut slc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    if !(*w).flags & WINDOW_ZOOMED != 0 {
        return -1 as ::core::ffi::c_int;
    }
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if (*wp).flags & PANE_ZOOMED != 0 {
            zoomed = wp;
        }
        if !(*wp).flags & PANE_FLOATOVERZOOM == 0 {
            if (*wp).flags & PANE_ZOOMED == 0 {
                slc = (*wp).saved_layout_cell as *mut layout_cell;
                if !(slc.is_null() || (*wp).layout_cell.is_null()) {
                    memcpy(
                        &raw mut (*slc).g as *mut ::core::ffi::c_void,
                        &raw mut (*(*wp).layout_cell).g as *const ::core::ffi::c_void,
                        ::core::mem::size_of::<layout_geometry>(),
                    );
                    memcpy(
                        &raw mut (*slc).fg as *mut ::core::ffi::c_void,
                        &raw mut (*(*wp).layout_cell).fg as *const ::core::ffi::c_void,
                        ::core::mem::size_of::<layout_geometry>(),
                    );
                }
            }
        }
        wp = (*wp).entry.tqe_next;
    }
    (*w).flags &= !WINDOW_ZOOMED;
    layout_free(w, 0 as ::core::ffi::c_int);
    (*w).layout_root = (*w).saved_layout_root;
    (*w).saved_layout_root = ::core::ptr::null_mut::<layout_cell>();
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        (*wp).layout_cell = (*wp).saved_layout_cell as *mut layout_cell;
        (*wp).saved_layout_cell = ::core::ptr::null_mut::<layout_cell>();
        (*wp).flags &= !PANE_ZOOMED;
        wp = (*wp).entry.tqe_next;
    }
    if !zoomed.is_null() && window_pane_is_floating(zoomed) != 0 {
        if !(*zoomed).zentry.tqe_next.is_null() {
            (*(*zoomed).zentry.tqe_next).zentry.tqe_prev = (*zoomed).zentry.tqe_prev;
        } else {
            (*w).z_index.tqh_last = (*zoomed).zentry.tqe_prev;
        }
        *(*zoomed).zentry.tqe_prev = (*zoomed).zentry.tqe_next;
        if zoomed == (*w).active {
            (*zoomed).zentry.tqe_next = (*w).z_index.tqh_first;
            if !(*zoomed).zentry.tqe_next.is_null() {
                (*(*w).z_index.tqh_first).zentry.tqe_prev = &raw mut (*zoomed).zentry.tqe_next;
            } else {
                (*w).z_index.tqh_last = &raw mut (*zoomed).zentry.tqe_next;
            }
            (*w).z_index.tqh_first = zoomed;
            (*zoomed).zentry.tqe_prev = &raw mut (*w).z_index.tqh_first;
        } else {
            wp = (*w).z_index.tqh_first;
            while !wp.is_null() {
                if window_pane_is_floating(wp) == 0 {
                    break;
                }
                wp = (*wp).zentry.tqe_next;
            }
            if wp.is_null() {
                (*zoomed).zentry.tqe_next = ::core::ptr::null_mut::<window_pane>();
                (*zoomed).zentry.tqe_prev = (*w).z_index.tqh_last;
                *(*w).z_index.tqh_last = zoomed;
                (*w).z_index.tqh_last = &raw mut (*zoomed).zentry.tqe_next;
            } else {
                (*zoomed).zentry.tqe_prev = (*wp).zentry.tqe_prev;
                (*zoomed).zentry.tqe_next = wp;
                *(*wp).zentry.tqe_prev = zoomed;
                (*wp).zentry.tqe_prev = &raw mut (*zoomed).zentry.tqe_next;
            }
        }
    }
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    if notify != 0 {
        events_fire_window(
            b"window-unzoomed\0".as_ptr() as *const ::core::ffi::c_char,
            w,
        );
        events_fire_window(
            b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
            w,
        );
    }
    redraw_invalidate_scene(w);
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_zoomed_pane(mut w: *mut window) -> *mut window_pane {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if !(*w).flags & WINDOW_ZOOMED != 0 {
        return ::core::ptr::null_mut::<window_pane>();
    }
    wp = *(*((*w).z_index.tqh_last as *mut window_panes_zindex)).tqh_last;
    while !wp.is_null() {
        if !(*wp).layout_cell.is_null() && window_pane_is_floating(wp) == 0 {
            return wp;
        }
        wp = *(*((*wp).zentry.tqe_prev as *mut window_panes_zindex)).tqh_last;
    }
    return ::core::ptr::null_mut::<window_pane>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_active_pane_is_over_zoom(mut w: *mut window) -> ::core::ffi::c_int {
    if !(*w).flags & WINDOW_ZOOMED != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if (*w).active.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if !(*(*w).active).flags & PANE_FLOATOVERZOOM != 0 {
        return 0 as ::core::ffi::c_int;
    }
    return window_pane_is_floating((*w).active);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_push_zoom(
    mut w: *mut window,
    mut always: ::core::ffi::c_int,
    mut flag: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = window_zoomed_pane(w);
    log_debug(
        b"%s: @%u %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_push_zoom\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        (flag != 0 && (*w).flags & WINDOW_ZOOMED != 0) as ::core::ffi::c_int,
    );
    if flag != 0 && (always != 0 || (*w).flags & WINDOW_ZOOMED != 0) {
        (*w).flags |= WINDOW_WASZOOMED;
    } else {
        (*w).flags &= !WINDOW_WASZOOMED;
    }
    if (*w).flags & WINDOW_WASZOOMED != 0 {
        (*w).was_zoomed = wp;
    } else {
        (*w).was_zoomed = ::core::ptr::null_mut::<window_pane>();
    }
    return (window_unzoom(w, 1 as ::core::ffi::c_int) == 0 as ::core::ffi::c_int)
        as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pop_zoom(mut w: *mut window) -> ::core::ffi::c_int {
    let mut wp: *mut window_pane = (*w).was_zoomed;
    log_debug(
        b"%s: @%u %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pop_zoom\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        ((*w).flags & WINDOW_WASZOOMED != 0) as ::core::ffi::c_int,
    );
    if (*w).flags & WINDOW_WASZOOMED != 0 {
        (*w).flags &= !WINDOW_WASZOOMED;
        (*w).was_zoomed = ::core::ptr::null_mut::<window_pane>();
        if !(*w).active.is_null()
            && (!(*(*w).active).flags & PANE_FLOATOVERZOOM != 0
                || window_pane_is_floating((*w).active) == 0)
        {
            wp = (*w).active;
        }
        if wp.is_null() || window_has_pane(w, wp) == 0 {
            wp = (*w).active;
        }
        if !wp.is_null() {
            return (window_zoom(wp) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
        }
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_add_pane(
    mut w: *mut window,
    mut other: *mut window_pane,
    mut hlimit: u_int,
    mut flags: ::core::ffi::c_int,
) -> *mut window_pane {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if other.is_null() {
        other = (*w).active;
    }
    wp = window_pane_create(w, (*w).sx, (*w).sy, hlimit);
    if (*w).panes.tqh_first.is_null() {
        log_debug(
            b"%s: @%u at start\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_add_pane\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id.get(),
        );
        (*wp).entry.tqe_next = (*w).panes.tqh_first;
        if !(*wp).entry.tqe_next.is_null() {
            (*(*w).panes.tqh_first).entry.tqe_prev = &raw mut (*wp).entry.tqe_next;
        } else {
            (*w).panes.tqh_last = &raw mut (*wp).entry.tqe_next;
        }
        (*w).panes.tqh_first = wp;
        (*wp).entry.tqe_prev = &raw mut (*w).panes.tqh_first;
    } else if flags & SPAWN_BEFORE != 0 {
        log_debug(
            b"%s: @%u before %%%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_add_pane\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id.get(),
            (*wp).id.get(),
        );
        if flags & SPAWN_FULLSIZE != 0 {
            (*wp).entry.tqe_next = (*w).panes.tqh_first;
            if !(*wp).entry.tqe_next.is_null() {
                (*(*w).panes.tqh_first).entry.tqe_prev = &raw mut (*wp).entry.tqe_next;
            } else {
                (*w).panes.tqh_last = &raw mut (*wp).entry.tqe_next;
            }
            (*w).panes.tqh_first = wp;
            (*wp).entry.tqe_prev = &raw mut (*w).panes.tqh_first;
        } else {
            (*wp).entry.tqe_prev = (*other).entry.tqe_prev;
            (*wp).entry.tqe_next = other;
            *(*other).entry.tqe_prev = wp;
            (*other).entry.tqe_prev = &raw mut (*wp).entry.tqe_next;
        }
    } else {
        log_debug(
            b"%s: @%u after %%%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_add_pane\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id.get(),
            (*wp).id.get(),
        );
        if flags & (SPAWN_FULLSIZE | SPAWN_FLOATING) != 0 {
            (*wp).entry.tqe_next = ::core::ptr::null_mut::<window_pane>();
            (*wp).entry.tqe_prev = (*w).panes.tqh_last;
            *(*w).panes.tqh_last = wp;
            (*w).panes.tqh_last = &raw mut (*wp).entry.tqe_next;
        } else {
            (*wp).entry.tqe_next = (*other).entry.tqe_next;
            if !(*wp).entry.tqe_next.is_null() {
                (*(*wp).entry.tqe_next).entry.tqe_prev = &raw mut (*wp).entry.tqe_next;
            } else {
                (*w).panes.tqh_last = &raw mut (*wp).entry.tqe_next;
            }
            (*other).entry.tqe_next = wp;
            (*wp).entry.tqe_prev = &raw mut (*other).entry.tqe_next;
        }
    }
    if !flags & SPAWN_FLOATING != 0 {
        (*wp).zentry.tqe_next = ::core::ptr::null_mut::<window_pane>();
        (*wp).zentry.tqe_prev = (*w).z_index.tqh_last;
        *(*w).z_index.tqh_last = wp;
        (*w).z_index.tqh_last = &raw mut (*wp).zentry.tqe_next;
    } else if !(*w).modal.is_null() {
        (*wp).zentry.tqe_next = (*(*w).modal).zentry.tqe_next;
        if !(*wp).zentry.tqe_next.is_null() {
            (*(*wp).zentry.tqe_next).zentry.tqe_prev = &raw mut (*wp).zentry.tqe_next;
        } else {
            (*w).z_index.tqh_last = &raw mut (*wp).zentry.tqe_next;
        }
        (*(*w).modal).zentry.tqe_next = wp;
        (*wp).zentry.tqe_prev = &raw mut (*(*w).modal).zentry.tqe_next;
    } else {
        (*wp).zentry.tqe_next = (*w).z_index.tqh_first;
        if !(*wp).zentry.tqe_next.is_null() {
            (*(*w).z_index.tqh_first).zentry.tqe_prev = &raw mut (*wp).zentry.tqe_next;
        } else {
            (*w).z_index.tqh_last = &raw mut (*wp).zentry.tqe_next;
        }
        (*w).z_index.tqh_first = wp;
        (*wp).zentry.tqe_prev = &raw mut (*w).z_index.tqh_first;
    }
    redraw_invalidate_scene(w);
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_lost_pane(mut w: *mut window, mut wp: *mut window_pane) {
    let mut lastwp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    log_debug(
        b"%s: @%u pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_lost_pane\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id.get(),
        (*wp).id.get(),
    );
    if wp == marked_pane.wp {
        server_clear_marked();
    }
    if wp == (*w).modal_last {
        (*w).modal_last = ::core::ptr::null_mut::<window_pane>();
    }
    if wp == (*w).was_zoomed {
        (*w).was_zoomed = ::core::ptr::null_mut::<window_pane>();
    }
    window_pane_stack_remove(&raw mut (*w).last_panes, wp);
    if wp == (*w).active {
        lastwp = ::core::ptr::null_mut::<window_pane>();
        if wp == (*w).modal {
            lastwp = (*w).modal_last;
            (*w).modal = ::core::ptr::null_mut::<window_pane>();
            (*w).modal_last = ::core::ptr::null_mut::<window_pane>();
        }
        if !lastwp.is_null() && window_has_pane(w, lastwp) != 0 {
            (*w).active = lastwp;
        } else {
            (*w).active = (*w).last_panes.tqh_first;
        }
        if (*w).active.is_null() {
            (*w).active = *(*((*wp).entry.tqe_prev as *mut window_panes)).tqh_last;
            if (*w).active.is_null() {
                (*w).active = (*wp).entry.tqe_next;
            }
        }
        if !(*w).active.is_null() {
            window_pane_stack_remove(&raw mut (*w).last_panes, (*w).active);
            (*(*w).active).flags |= PANE_CHANGED;
            window_fire_pane_changed(w, (*w).active, wp);
            window_update_focus(w);
        }
    } else if wp == (*w).modal {
        (*w).modal_last = ::core::ptr::null_mut::<window_pane>();
        (*w).modal = (*w).modal_last;
    }
    redraw_invalidate_scene(w);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_remove_pane(mut w: *mut window, mut wp: *mut window_pane) {
    window_lost_pane(w, wp);
    if !(*wp).entry.tqe_next.is_null() {
        (*(*wp).entry.tqe_next).entry.tqe_prev = (*wp).entry.tqe_prev;
    } else {
        (*w).panes.tqh_last = (*wp).entry.tqe_prev;
    }
    *(*wp).entry.tqe_prev = (*wp).entry.tqe_next;
    if !(*wp).zentry.tqe_next.is_null() {
        (*(*wp).zentry.tqe_next).zentry.tqe_prev = (*wp).zentry.tqe_prev;
    } else {
        (*w).z_index.tqh_last = (*wp).zentry.tqe_prev;
    }
    *(*wp).zentry.tqe_prev = (*wp).zentry.tqe_next;
    redraw_invalidate_scene(w);
    window_pane_destroy(wp);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_at_index(
    mut w: *mut window,
    mut idx: u_int,
) -> *mut window_pane {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut n: u_int = 0;
    n = options_get_number(
        (*w).options,
        b"pane-base-index\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if n == idx {
            return wp;
        }
        n = n.wrapping_add(1);
        wp = (*wp).entry.tqe_next;
    }
    return ::core::ptr::null_mut::<window_pane>();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_next_by_number(
    mut w: *mut window,
    mut wp: *mut window_pane,
    mut n: u_int,
) -> *mut window_pane {
    while n > 0 as u_int {
        wp = (*wp).entry.tqe_next;
        if wp.is_null() {
            wp = (*w).panes.tqh_first;
        }
        n = n.wrapping_sub(1);
    }
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_previous_by_number(
    mut w: *mut window,
    mut wp: *mut window_pane,
    mut n: u_int,
) -> *mut window_pane {
    while n > 0 as u_int {
        wp = *(*((*wp).entry.tqe_prev as *mut window_panes)).tqh_last;
        if wp.is_null() {
            wp = *(*((*w).panes.tqh_last as *mut window_panes)).tqh_last;
        }
        n = n.wrapping_sub(1);
    }
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_index(
    mut wp: *mut window_pane,
    mut i: *mut u_int,
) -> ::core::ffi::c_int {
    let mut w: *mut window = (*wp).window;
    let mut wq: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    *i = options_get_number(
        (*w).options,
        b"pane-base-index\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    wq = (*w).panes.tqh_first;
    while !wq.is_null() {
        if wp == wq {
            return 0 as ::core::ffi::c_int;
        }
        *i = (*i).wrapping_add(1);
        wq = (*wq).entry.tqe_next;
    }
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_zindex(
    mut wp: *mut window_pane,
    mut i: *mut u_int,
) -> ::core::ffi::c_int {
    let mut w: *mut window = (*wp).window;
    let mut wq: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    *i = 0 as u_int;
    wq = (*w).z_index.tqh_first;
    while !wq.is_null() {
        if wq == wp {
            if window_pane_is_floating(wp) == 0 {
                *i = (*i).wrapping_add(1);
            }
            return 0 as ::core::ffi::c_int;
        }
        if window_pane_is_floating(wq) != 0 {
            *i = (*i).wrapping_add(1);
        }
        wq = (*wq).zentry.tqe_next;
    }
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_last_index(
    mut wp: *mut window_pane,
    mut i: *mut u_int,
) -> ::core::ffi::c_int {
    let mut w: *mut window = (*wp).window;
    let mut wq: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    *i = 0 as u_int;
    wq = (*w).last_panes.tqh_first;
    while !wq.is_null() {
        if wq == wp {
            return 0 as ::core::ffi::c_int;
        }
        *i = (*i).wrapping_add(1);
        wq = (*wq).sentry.tqe_next;
    }
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_count_panes(
    mut w: *mut window,
    mut with_floating: ::core::ffi::c_int,
) -> u_int {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut n: u_int = 0 as u_int;
    wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if with_floating != 0 || window_pane_is_floating(wp) == 0 {
            n = n.wrapping_add(1);
        }
        wp = (*wp).entry.tqe_next;
    }
    return n;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_destroy_panes(mut w: *mut window) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    while !(*w).last_panes.tqh_first.is_null() {
        wp = (*w).last_panes.tqh_first;
        window_pane_stack_remove(&raw mut (*w).last_panes, wp);
    }
    while !(*w).panes.tqh_first.is_null() {
        wp = (*w).panes.tqh_first;
        if !(*wp).entry.tqe_next.is_null() {
            (*(*wp).entry.tqe_next).entry.tqe_prev = (*wp).entry.tqe_prev;
        } else {
            (*w).panes.tqh_last = (*wp).entry.tqe_prev;
        }
        *(*wp).entry.tqe_prev = (*wp).entry.tqe_next;
        if !(*wp).zentry.tqe_next.is_null() {
            (*(*wp).zentry.tqe_next).zentry.tqe_prev = (*wp).zentry.tqe_prev;
        } else {
            (*w).z_index.tqh_last = (*wp).zentry.tqe_prev;
        }
        *(*wp).zentry.tqe_prev = (*wp).zentry.tqe_next;
        window_pane_destroy(wp);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_printable_flags(
    mut wl: *mut winlink,
    mut escape: ::core::ffi::c_int,
) -> *const ::core::ffi::c_char {
    let mut s: *mut session = (*wl).session;
    static mut flags: [::core::ffi::c_char; 32] = [0; 32];
    let mut pos: u_int = 0 as u_int;
    if (*wl).flags & WINLINK_ACTIVITY != 0 {
        let c2rust_fresh3 = pos;
        pos = pos.wrapping_add(1);
        flags[c2rust_fresh3 as usize] = '#' as ::core::ffi::c_char;
        if escape != 0 {
            let c2rust_fresh4 = pos;
            pos = pos.wrapping_add(1);
            flags[c2rust_fresh4 as usize] = '#' as ::core::ffi::c_char;
        }
    }
    if (*wl).flags & WINLINK_BELL != 0 {
        let c2rust_fresh5 = pos;
        pos = pos.wrapping_add(1);
        flags[c2rust_fresh5 as usize] = '!' as ::core::ffi::c_char;
    }
    if (*wl).flags & WINLINK_SILENCE != 0 {
        let c2rust_fresh6 = pos;
        pos = pos.wrapping_add(1);
        flags[c2rust_fresh6 as usize] = '~' as ::core::ffi::c_char;
    }
    if wl == (*s).curw {
        let c2rust_fresh7 = pos;
        pos = pos.wrapping_add(1);
        flags[c2rust_fresh7 as usize] = '*' as ::core::ffi::c_char;
    }
    if wl == (*s).lastw.tqh_first {
        let c2rust_fresh8 = pos;
        pos = pos.wrapping_add(1);
        flags[c2rust_fresh8 as usize] = '-' as ::core::ffi::c_char;
    }
    if server_check_marked() != 0 && wl == marked_pane.wl {
        let c2rust_fresh9 = pos;
        pos = pos.wrapping_add(1);
        flags[c2rust_fresh9 as usize] = 'M' as ::core::ffi::c_char;
    }
    if !(*(*wl).window).modal.is_null() {
        let c2rust_fresh10 = pos;
        pos = pos.wrapping_add(1);
        flags[c2rust_fresh10 as usize] = 'O' as ::core::ffi::c_char;
    }
    if (*(*wl).window).flags & WINDOW_ZOOMED != 0 {
        let c2rust_fresh11 = pos;
        pos = pos.wrapping_add(1);
        flags[c2rust_fresh11 as usize] = 'Z' as ::core::ffi::c_char;
    }
    flags[pos as usize] = '\0' as ::core::ffi::c_char;
    return &raw mut flags as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_printable_flags(
    mut wp: *mut window_pane,
) -> *const ::core::ffi::c_char {
    let mut w: *mut window = (*wp).window;
    static mut flags: [::core::ffi::c_char; 32] = [0; 32];
    let mut pos: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if wp == (*w).active {
        let c2rust_fresh12 = pos;
        pos += 1;
        flags[c2rust_fresh12 as usize] = '*' as ::core::ffi::c_char;
    }
    if wp == (*w).last_panes.tqh_first {
        let c2rust_fresh13 = pos;
        pos += 1;
        flags[c2rust_fresh13 as usize] = '-' as ::core::ffi::c_char;
    }
    if (*wp).flags & PANE_ZOOMED != 0 {
        let c2rust_fresh14 = pos;
        pos += 1;
        flags[c2rust_fresh14 as usize] = 'Z' as ::core::ffi::c_char;
    }
    if window_pane_is_floating(wp) != 0 {
        let c2rust_fresh15 = pos;
        pos += 1;
        flags[c2rust_fresh15 as usize] = 'F' as ::core::ffi::c_char;
    }
    if (*wp).flags & PANE_FLOATOVERZOOM != 0 {
        let c2rust_fresh16 = pos;
        pos += 1;
        flags[c2rust_fresh16 as usize] = 'A' as ::core::ffi::c_char;
    }
    if wp == (*w).modal {
        let c2rust_fresh17 = pos;
        pos += 1;
        flags[c2rust_fresh17 as usize] = 'O' as ::core::ffi::c_char;
    }
    flags[pos as usize] = '\0' as ::core::ffi::c_char;
    return &raw mut flags as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_find_by_id_str(
    mut s: *const ::core::ffi::c_char,
) -> *mut window_pane {
    let mut errstr: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut id = PaneId::new(0);
    if *s as ::core::ffi::c_int != '%' as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<window_pane>();
    }
    id = PaneId::new(strtonum(
        s.offset(1 as ::core::ffi::c_int as isize),
        0 as ::core::ffi::c_longlong,
        UINT_MAX as ::core::ffi::c_longlong,
        &raw mut errstr,
    ) as u_int);
    if !errstr.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    return window_pane_find_by_id(id);
}
pub unsafe fn window_pane_find_by_id(id: PaneId) -> *mut window_pane {
    let mut wp: window_pane = window_pane {
        id: PaneId::new(0),
        model: None,
        key: None,
        pending_lifecycle: None,
        references: 0,
        active_point: 0,
        window: ::core::ptr::null_mut::<window>(),
        options: ::core::ptr::null_mut::<options>(),
        layout_cell: ::core::ptr::null_mut::<layout_cell>(),
        saved_layout_cell: ::core::ptr::null_mut::<layout_cell>(),
        sx: 0,
        sy: 0,
        xoff: 0,
        yoff: 0,
        flags: 0,
        sync_dirty: ::core::ptr::null_mut::<bitstr_t>(),
        sync_dirty_size: 0,
        sb_slider_y: 0,
        sb_slider_h: 0,
        sb_auto_visible: 0,
        sb_auto_hover: 0,
        scrollbar_deadline_order: None,
        argc: 0,
        argv: ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        shell: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        cwd: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        pid: 0,
        tty: [0; 32],
        status: 0,
        dead_time: timeval {
            tv_sec: 0,
            tv_usec: 0,
        },
        wait_item: ::core::ptr::null_mut::<cmdq_item>(),
        editor: ::core::ptr::null_mut::<spawn_editor_state>(),
        output_generation: 0,
        last_output_time: 0,
        last_prompt_time: 0,
        cmd_start_time: 0,
        cmd_end_time: 0,
        cmd_status: 0,
        fd: 0,
        endpoint: EndpointHandle::NULL,
        offset: window_pane_offset { used: 0 },
        base_offset: 0,
        resize_queue: window_pane_resizes {
            tqh_first: ::core::ptr::null_mut::<window_pane_resize>(),
            tqh_last: ::core::ptr::null_mut::<*mut window_pane_resize>(),
        },
        resize_deadline_order: None,
        sync_deadline_order: None,
        ictx: ::core::ptr::null_mut::<input_ctx>(),
        cached_gc: grid_cell {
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
        },
        cached_active_gc: grid_cell {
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
        },
        cached_dim: 0,
        cached_active_dim: 0,
        palette: colour_palette {
            fg: 0,
            bg: 0,
            palette: ::core::ptr::null_mut::<::core::ffi::c_int>(),
            default_palette: ::core::ptr::null_mut::<::core::ffi::c_int>(),
        },
        last_theme: client_theme::THEME_UNKNOWN,
        border_status_line: style_line_entry {
            expanded: ::core::ptr::null_mut::<::core::ffi::c_char>(),
            ranges: style_ranges {
                tqh_first: ::core::ptr::null_mut::<style_range>(),
                tqh_last: ::core::ptr::null_mut::<*mut style_range>(),
            },
        },
        pipe_fd: 0,
        pipe_pid: 0,
        pipe_endpoint: EndpointHandle::NULL,
        pipe_offset: window_pane_offset { used: 0 },
        screen: ::core::ptr::null_mut::<screen>(),
        base: screen {
            title: ::core::ptr::null_mut::<::core::ffi::c_char>(),
            path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
            titles: ::core::ptr::null_mut::<screen_titles>(),
            ntitles: 0,
            grid: ::core::ptr::null_mut::<grid>(),
            cx: 0,
            cy: 0,
            cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            default_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            ccolour: 0,
            default_ccolour: 0,
            rupper: 0,
            rlower: 0,
            mode: 0,
            default_mode: 0,
            saved_cx: 0,
            saved_cy: 0,
            saved_grid: ::core::ptr::null_mut::<grid>(),
            saved_cell: grid_cell {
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
            },
            saved_flags: 0,
            tabs: ::core::ptr::null_mut::<bitstr_t>(),
            sel: ::core::ptr::null_mut::<screen_sel>(),
            write_list: ::core::ptr::null_mut::<screen_write_cline>(),
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
            progress_bar: progress_bar {
                state: progress_bar_state::PROGRESS_BAR_HIDDEN,
                progress: 0,
            },
        },
        status_screen: screen {
            title: ::core::ptr::null_mut::<::core::ffi::c_char>(),
            path: ::core::ptr::null_mut::<::core::ffi::c_char>(),
            titles: ::core::ptr::null_mut::<screen_titles>(),
            ntitles: 0,
            grid: ::core::ptr::null_mut::<grid>(),
            cx: 0,
            cy: 0,
            cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            default_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
            ccolour: 0,
            default_ccolour: 0,
            rupper: 0,
            rlower: 0,
            mode: 0,
            default_mode: 0,
            saved_cx: 0,
            saved_cy: 0,
            saved_grid: ::core::ptr::null_mut::<grid>(),
            saved_cell: grid_cell {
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
            },
            saved_flags: 0,
            tabs: ::core::ptr::null_mut::<bitstr_t>(),
            sel: ::core::ptr::null_mut::<screen_sel>(),
            write_list: ::core::ptr::null_mut::<screen_write_cline>(),
            hyperlinks: ::core::ptr::null_mut::<hyperlinks>(),
            progress_bar: progress_bar {
                state: progress_bar_state::PROGRESS_BAR_HIDDEN,
                progress: 0,
            },
        },
        modes: C2Rust_Unnamed_28 {
            tqh_first: ::core::ptr::null_mut::<window_mode_entry>(),
            tqh_last: ::core::ptr::null_mut::<*mut window_mode_entry>(),
        },
        searchstr: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        searchregex: 0,
        prompt: ::core::ptr::null_mut::<prompt>(),
        prompt_data: ::core::ptr::null_mut::<window_pane_prompt>(),
        prompt_cx: 0,
        border_gc_set: 0,
        border_gc: grid_cell {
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
        },
        active_border_gc_set: 0,
        active_border_gc: grid_cell {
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
        },
        control_bg: 0,
        control_fg: 0,
        scrollbar_style: style {
            gc: grid_cell {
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
            },
            ignore: 0,
            dim: 0,
            fill: 0,
            align: style_align::STYLE_ALIGN_DEFAULT,
            list: style_list::STYLE_LIST_OFF,
            range_type: style_range_type::STYLE_RANGE_NONE,
            range_argument: 0,
            range_string: [0; 16],
            width: 0,
            width_percentage: 0,
            pad: 0,
            default_type: style_default_type::STYLE_DEFAULT_BASE,
            link: 0,
        },
        r: visible_ranges {
            ranges: ::core::ptr::null_mut::<visible_range>(),
            used: 0,
            size: 0,
        },
        entry: C2Rust_Unnamed_27 {
            tqe_next: ::core::ptr::null_mut::<window_pane>(),
            tqe_prev: ::core::ptr::null_mut::<*mut window_pane>(),
        },
        sentry: C2Rust_Unnamed_26 {
            tqe_next: ::core::ptr::null_mut::<window_pane>(),
            tqe_prev: ::core::ptr::null_mut::<*mut window_pane>(),
        },
        zentry: C2Rust_Unnamed_25 {
            tqe_next: ::core::ptr::null_mut::<window_pane>(),
            tqe_prev: ::core::ptr::null_mut::<*mut window_pane>(),
        },
        tree_entry: C2Rust_Unnamed_24 {
            rbe_left: ::core::ptr::null_mut::<window_pane>(),
            rbe_right: ::core::ptr::null_mut::<window_pane>(),
            rbe_parent: ::core::ptr::null_mut::<window_pane>(),
            rbe_color: 0,
        },
    };
    wp.id = id;
    return window_pane_tree_RB_FIND(&raw mut all_window_panes, &raw mut wp);
}
unsafe extern "C" fn window_pane_create(
    mut w: *mut window,
    mut sx: u_int,
    mut sy: u_int,
    mut hlimit: u_int,
) -> *mut window_pane {
    let mut host: [::core::ffi::c_char; 65] = [0; 65];
    let model = (*w)
        .model
        .expect("registered window must have a model owner");
    let mut root = Box::<window_pane>::new_uninit();
    root.as_mut_ptr().write_bytes(0, 1);
    let mut root = root.assume_init();
    let wp = Box::as_mut(&mut root) as *mut window_pane;
    (*wp).model = Some(model);
    (*wp).references = 1 as ::core::ffi::c_int;
    (*wp).window = w as *mut window;
    let c2rust_fresh2 = next_window_pane_id;
    next_window_pane_id = next_window_pane_id.wrapping_add(1);
    (*wp).id = PaneId::new(c2rust_fresh2);
    let key = model.with_registry(|registry| registry.try_insert_pane(root));
    let key = match key {
        Ok(key) => key,
        Err(_) => fatalx(b"failed to register pane\0".as_ptr() as *const ::core::ffi::c_char),
    };
    (*wp).key = Some(key);
    (*wp).resize_deadline_order = Some(allocate_owner_deadline_order(model));
    (*wp).sync_deadline_order = Some(allocate_owner_deadline_order(model));
    (*wp).scrollbar_deadline_order = Some(allocate_owner_deadline_order(model));
    window_pane_tree_RB_INSERT(&raw mut all_window_panes, wp);
    (*wp).options = options_create((*w).options);
    (*wp).flags = PANE_STYLECHANGED;
    (*wp).cmd_status = -1 as ::core::ffi::c_int;
    (*wp).fd = -1 as ::core::ffi::c_int;
    (*wp).modes.tqh_first = ::core::ptr::null_mut::<window_mode_entry>();
    (*wp).modes.tqh_last = &raw mut (*wp).modes.tqh_first;
    (*wp).resize_queue.tqh_first = ::core::ptr::null_mut::<window_pane_resize>();
    (*wp).resize_queue.tqh_last = &raw mut (*wp).resize_queue.tqh_first;
    (*wp).sx = sx;
    (*wp).sy = sy;
    (*wp).pipe_fd = -1 as ::core::ffi::c_int;
    (*wp).control_bg = -1 as ::core::ffi::c_int;
    (*wp).control_fg = -1 as ::core::ffi::c_int;
    style_set_scrollbar_style_from_option(model, &raw mut (*wp).scrollbar_style, (*wp).options);
    colour_palette_init(&raw mut (*wp).palette);
    colour_palette_from_option(&raw mut (*wp).palette, (*wp).options);
    screen_init(&raw mut (*wp).base, sx, sy, hlimit);
    (*wp).screen = &raw mut (*wp).base;
    window_pane_default_cursor(wp);
    screen_init(
        &raw mut (*wp).status_screen,
        1 as u_int,
        1 as u_int,
        0 as u_int,
    );
    style_ranges_init(&raw mut (*wp).border_status_line.ranges);
    if gethostname(
        &raw mut host as *mut ::core::ffi::c_char,
        ::core::mem::size_of::<[::core::ffi::c_char; 65]>(),
    ) == 0 as ::core::ffi::c_int
    {
        screen_set_title(
            &raw mut (*wp).base,
            &raw mut host as *mut ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
        );
    }
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_wait_finish(mut wp: *mut window_pane) {
    let mut item: *mut cmdq_item = (*wp).wait_item;
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut retval: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if item.is_null() {
        return;
    }
    (*wp).wait_item = ::core::ptr::null_mut::<cmdq_item>();
    if (*wp).flags & PANE_STATUSREADY != 0 {
        if (*wp).status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
            retval = ((*wp).status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int;
        } else if (((*wp).status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int)
            as ::core::ffi::c_schar as ::core::ffi::c_int
            >> 1 as ::core::ffi::c_int
            > 0 as ::core::ffi::c_int
        {
            retval = ((*wp).status & 0x7f as ::core::ffi::c_int) + 128 as ::core::ffi::c_int;
        }
    }
    c = cmdq_get_client(item);
    if !c.is_null() && (*c).session.is_null() {
        (*c).retval = retval;
    }
    cmdq_continue(item);
}
unsafe extern "C" fn window_pane_free_modes(mut wp: *mut window_pane) {
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    while !(*wp).modes.tqh_first.is_null() {
        wme = (*wp).modes.tqh_first;
        if !(*wme).entry.tqe_next.is_null() {
            (*(*wme).entry.tqe_next).entry.tqe_prev = (*wme).entry.tqe_prev;
        } else {
            (*wp).modes.tqh_last = (*wme).entry.tqe_prev;
        }
        *(*wme).entry.tqe_prev = (*wme).entry.tqe_next;
        (*(*wme).mode).free.expect("non-null function pointer")(wme);
        free(wme as *mut ::core::ffi::c_void);
    }
    (*wp).screen = &raw mut (*wp).base;
}
pub(crate) unsafe fn window_pane_handle_scrollbar_due(wp: *mut window_pane, due: DueDeadline) {
    let Some(key) = (*wp).key else {
        return;
    };
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneScrollbar {
        return;
    }
    (*wp).sb_auto_hover = 0 as ::core::ffi::c_int;
    window_pane_scrollbar_hide(wp);
}
unsafe extern "C" fn window_pane_scrollbar_auto_hide(
    mut wp: *mut window_pane,
) -> ::core::ffi::c_int {
    return ((*(*wp).window).sb == PANE_SCROLLBARS_MODAL
        || (*(*wp).window).sb == PANE_SCROLLBARS_AUTOHIDE) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_overlay_visible(
    mut wp: *mut window_pane,
) -> ::core::ffi::c_int {
    return (window_pane_scrollbar_overlay(wp) != 0 && window_pane_scrollbar_visible(wp) != 0)
        as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_redraw(mut wp: *mut window_pane) {
    if window_pane_scrollbar_visible(wp) == 0 {
        return;
    }
    if window_pane_scrollbar_overlay_visible(wp) != 0 {
        (*wp).flags |= PANE_REDRAW;
        return;
    }
    (*wp).flags |= PANE_REDRAWSCROLLBAR;
}
unsafe extern "C" fn window_pane_scrollbar_redraw_visibility(mut wp: *mut window_pane) {
    redraw_invalidate_scene((*wp).window);
    (*wp).flags |= PANE_REDRAW;
    server_redraw_window((*wp).window);
}
unsafe extern "C" fn window_pane_destroy(mut wp: *mut window_pane) {
    window_pane_wait_finish(wp);
    spawn_editor_finish(wp);
    window_pane_tree_RB_REMOVE(&raw mut all_window_panes, wp);
    (*wp).flags |= PANE_DESTROYED;
    // Parent-facing callbacks and timers must finish while the window is alive.
    window_pane_prepare_destroy(wp);
    match window_pane_request_final_free(wp) {
        PaneLifecycleResult::Ready => window_pane_finish_destroy(wp),
        PaneLifecycleResult::Pending | PaneLifecycleResult::Busy => {}
    }
}

unsafe fn window_pane_prepare_destroy(wp: *mut window_pane) {
    window_pane_clear_prompt(wp);
    window_pane_free_modes(wp);
    screen_write_clear_dirty(wp);
    if !(*wp).ictx.is_null() {
        input_free((*wp).ictx);
        (*wp).ictx = ::core::ptr::null_mut::<input_ctx>();
    }
    let model = (*wp).model.expect("registered pane has no model handle");
    let key = (*wp).key.expect("registered pane has no model key");
    model.remove_deadline_owner(DeadlineOwner::Pane(key));
    window_pane_clear_resizes(wp, ::core::ptr::null_mut::<window_pane_resize>());
}

unsafe fn window_pane_finish_destroy(wp: *mut window_pane) {
    window_pane_remove_ref(
        wp,
        b"window_pane_destroy\0".as_ptr() as *const ::core::ffi::c_char,
    );
}
unsafe extern "C" fn window_pane_free(mut wp: *mut window_pane) {
    let model = (*wp)
        .model
        .expect("registered pane must have a model owner");
    let key = (*wp).key.expect("registered pane must have a key");
    log_debug(
        b"pane %%%u freed (%d references)\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
        (*wp).references,
    );
    free((*wp).searchstr as *mut ::core::ffi::c_void);
    screen_free(&raw mut (*wp).status_screen);
    screen_free(&raw mut (*wp).base);
    free((*wp).r.ranges as *mut ::core::ffi::c_void);
    options_free((*wp).options);
    free((*wp).cwd as *mut ::core::ffi::c_void);
    free((*wp).shell as *mut ::core::ffi::c_void);
    cmd_free_argv((*wp).argc, (*wp).argv);
    colour_palette_free(&raw mut (*wp).palette);
    style_ranges_free(&raw mut (*wp).border_status_line.ranges);
    free((*wp).border_status_line.expanded as *mut ::core::ffi::c_void);
    let root = model.with_registry(|registry| registry.remove_pane(key));
    let Some(root) = root else {
        fatalx(b"failed to remove pane root\0".as_ptr() as *const ::core::ffi::c_char);
    };
    if !::core::ptr::eq(Box::as_ref(&root) as *const window_pane, wp.cast_const()) {
        fatalx(b"pane root pointer mismatch\0".as_ptr() as *const ::core::ffi::c_char);
    }
    drop(root);
}
/// Native endpoint of the pane PTY, if the pane has one.
pub(crate) unsafe fn window_pane_endpoint<'a>(
    wp: *mut window_pane,
) -> Option<&'a mut NativeEndpoint> {
    let endpoint = (*wp).endpoint.get();
    if endpoint.is_null() {
        None
    } else {
        Some(&mut *endpoint)
    }
}

pub(crate) unsafe fn window_pane_pipe_endpoint<'a>(
    wp: *mut window_pane,
) -> Option<&'a mut NativeEndpoint> {
    let endpoint = (*wp).pipe_endpoint.get();
    if endpoint.is_null() {
        None
    } else {
        Some(&mut *endpoint)
    }
}

/// Bytes read from the PTY and not yet drained by the minimum consumer
/// (upstream: EVBUFFER_LENGTH of the pane bufferevent input).
pub(crate) unsafe fn window_pane_input_len(wp: *mut window_pane) -> size_t {
    window_pane_endpoint(wp).map_or(0, |endpoint| endpoint.ingress.len())
}

pub(crate) unsafe fn window_pane_drain_input(wp: *mut window_pane, len: size_t) {
    if let Some(endpoint) = window_pane_endpoint(wp) {
        let len = len.min(endpoint.ingress.len());
        endpoint.ingress.drain(..len);
    }
}

pub(crate) unsafe fn window_pane_set_read_enabled(wp: *mut window_pane, enabled: bool) {
    if let Some(endpoint) = window_pane_endpoint(wp) {
        endpoint.set_read_enabled(enabled);
    }
}

/// Queue bytes for the pane PTY (upstream: bufferevent_write(wp->event)).
pub unsafe fn window_pane_write(wp: *mut window_pane, bytes: &[u8]) {
    if let Some(endpoint) = window_pane_endpoint(wp) {
        endpoint.write(bytes);
    }
}

pub(crate) unsafe fn window_pane_write_raw(
    wp: *mut window_pane,
    data: *const ::core::ffi::c_void,
    len: size_t,
) {
    if len != 0 && !data.is_null() {
        window_pane_write(wp, ::core::slice::from_raw_parts(data.cast::<u8>(), len));
    }
}

/// Bytes queued for the pipe-pane child but not yet written.
pub(crate) unsafe fn window_pane_pipe_queue(wp: *mut window_pane) -> size_t {
    window_pane_pipe_endpoint(wp).map_or(0, |endpoint| endpoint.pending_write_bytes())
}

/// One quantum of PTY output arrived: fan out to the pipe, control clients and
/// the display, then close the read gate until the minimum consumer offset is
/// recomputed (upstream window_pane_read_callback + bufferevent_disable).
unsafe fn window_pane_read_turn(wp: *mut window_pane) {
    let mut wpo: *mut window_pane_offset = &raw mut (*wp).pipe_offset;
    let mut new_data: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut new_size: size_t = 0;
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if (*wp).pipe_fd != -1 as ::core::ffi::c_int {
        new_data = window_pane_get_new_data(wp, wpo, &raw mut new_size) as *mut ::core::ffi::c_char;
        if new_size > 0 as size_t {
            #[cfg(soma_internal_resource_probe)]
            let probe_pipe_before = window_pane_pipe_queue(wp);
            if let Some(pipe) = window_pane_pipe_endpoint(wp) {
                pipe.write(::core::slice::from_raw_parts(
                    new_data.cast::<u8>(),
                    new_size,
                ));
            }
            #[cfg(soma_internal_resource_probe)]
            crate::runtime::probe::observe_pipe_enqueue(
                (*wp).id.get(),
                new_size,
                probe_pipe_before,
                window_pane_pipe_queue(wp),
            );
            window_pane_update_used_data(wp, wpo, new_size);
        }
    }
    log_debug(
        b"%%%u has %zu bytes\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
        window_pane_input_len(wp),
    );
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c).session.is_null() && (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
            control_write_output(c, wp);
        }
        c = (*c).entry.tqe_next;
    }
    input_parse_pane(wp);
    window_pane_set_read_enabled(wp, false);
}

/// Route an endpoint task event to the pane owning `source`. Returns false
/// when no pane PTY matches.
pub(crate) unsafe fn window_pane_endpoint_event(
    io: &mut IoContext<'_>,
    source: ResourceEpoch,
    event: &JobDriverEvent,
) -> bool {
    let model = io.model_handle();
    let panes = model.with_registry(|registry| registry.pane_pointers());
    for wp in panes {
        if let Some(endpoint) = window_pane_endpoint(wp)
            && endpoint.is_source(source)
        {
            endpoint.observe(event);
            match event {
                JobDriverEvent::Output { .. } => window_pane_read_turn(wp),
                JobDriverEvent::WriteProgress { .. } => {}
                JobDriverEvent::Terminal { cause, .. } => {
                    log_debug(
                        b"%%%u error\0".as_ptr() as *const ::core::ffi::c_char,
                        (*wp).id.get(),
                    );
                    // A close requested by the owner is not a pane error.
                    if *cause != JobTerminalCause::Cancelled {
                        (*wp).flags |= PANE_EXITED;
                        if window_pane_destroy_ready(wp) != 0 {
                            server_destroy_pane(wp, 1 as ::core::ffi::c_int);
                        }
                    }
                }
            }
            return true;
        }
    }
    false
}

unsafe fn window_pane_request_final_free(wp: *mut window_pane) -> PaneLifecycleResult {
    let action = PaneCloseAction::FinalFree;
    let window = (*wp).window;
    if !window.is_null()
        && let Some(pending) = window_pending_lifecycle(window)
    {
        pending.queued.push_back(WindowQueuedAction::Pane {
            pane: (*wp).key.expect("registered pane must have a key"),
            action,
        });
        return PaneLifecycleResult::Pending;
    }
    window_pane_enqueue_lifecycle(wp, action)
}

pub(crate) unsafe fn window_pane_request_server_destroy(
    wp: *mut window_pane,
    notify: bool,
) -> PaneLifecycleResult {
    let action = PaneCloseAction::ServerDestroy { notify };
    let window = (*wp).window;
    if !window.is_null()
        && let Some(pending) = window_pending_lifecycle(window)
    {
        pending.queued.push_back(WindowQueuedAction::Pane {
            pane: (*wp).key.expect("registered pane must have a key"),
            action,
        });
        return PaneLifecycleResult::Pending;
    }
    window_pane_enqueue_lifecycle(wp, action)
}

pub(crate) unsafe fn window_pane_request_respawn(
    wp: *mut window_pane,
    request: OwnedRespawnRequest,
) -> PaneLifecycleResult {
    let action = PaneCloseAction::Respawn(request);
    let window = (*wp).window;
    if let Some(pending) = window_pending_lifecycle(window) {
        pending.queued.push_back(WindowQueuedAction::Pane {
            pane: (*wp).key.expect("registered pane must have a key"),
            action,
        });
        return PaneLifecycleResult::Pending;
    }
    window_pane_enqueue_lifecycle(wp, action)
}

pub(crate) unsafe fn window_pane_request_pipe_close(wp: *mut window_pane) -> PaneLifecycleResult {
    if (*wp).pending_lifecycle.is_some() {
        return PaneLifecycleResult::Pending;
    }
    window_pane_enqueue_lifecycle(wp, PaneCloseAction::PipeClose)
}

pub(crate) unsafe fn window_pane_request_pipe_command(
    wp: *mut window_pane,
    request: OwnedPipePaneRequest,
) -> PaneLifecycleResult {
    let action = PaneCloseAction::PipeCommand(request);
    let window = (*wp).window;
    if !window.is_null()
        && let Some(pending) = window_pending_lifecycle(window)
    {
        pending.queued.push_back(WindowQueuedAction::Pane {
            pane: (*wp).key.expect("registered pane must have a key"),
            action,
        });
        return PaneLifecycleResult::Pending;
    }
    window_pane_enqueue_lifecycle(wp, action)
}

pub(crate) unsafe fn window_pane_respawn_needs_close(wp: *mut window_pane) -> bool {
    (*wp).pending_lifecycle.is_some()
        || !(*wp).endpoint.get().is_null()
        || !(*wp).pipe_endpoint.get().is_null()
        || (!(*wp).window.is_null() && !(*(*wp).window).pending_lifecycle.is_null())
}

pub(crate) unsafe fn window_respawn_needs_close(w: *mut window) -> bool {
    if !(*w).pending_lifecycle.is_null() {
        return true;
    }
    let mut pane = (*w).panes.tqh_first;
    while !pane.is_null() {
        if (*pane).pending_lifecycle.is_some()
            || !(*pane).endpoint.get().is_null()
            || !(*pane).pipe_endpoint.get().is_null()
        {
            return true;
        }
        pane = (*pane).entry.tqe_next;
    }
    false
}

unsafe fn window_pane_enqueue_lifecycle(
    wp: *mut window_pane,
    action: PaneCloseAction,
) -> PaneLifecycleResult {
    if let Some(pending) = (*wp).pending_lifecycle.as_mut() {
        pending.queued.push_back(action);
        return PaneLifecycleResult::Pending;
    }
    let close = action.close_set(wp);
    (*wp).pending_lifecycle = Some(crate::platform::opaque::OpaqueBox::new(
        PanePendingLifecycle {
            pane: (*wp).key.expect("registered pane must have a key"),
            close: Some(close),
            action: Some(action),
            queued: VecDeque::new(),
        },
    ));
    PaneLifecycleResult::Pending
}

pub(crate) unsafe fn window_request_respawn(w: *mut window, request: OwnedRespawnRequest) {
    if let Some(pending) = window_pending_lifecycle(w) {
        pending
            .queued
            .push_back(WindowQueuedAction::Respawn(request));
        return;
    }
    window_add_ref(
        w,
        b"window lifecycle\0".as_ptr() as *const ::core::ffi::c_char,
    );
    (*w).pending_lifecycle = Box::into_raw(Box::new(WindowPendingLifecycle {
        window: (*w).key.expect("registered window must have a key"),
        close: None,
        respawn: Some(request),
        queued: VecDeque::new(),
    }))
    .cast();
}

unsafe fn window_pane_finish_close_set(wp: *mut window_pane, close: PaneCloseSet) {
    if !close.pane.is_null() {
        if (*wp).endpoint.get() == close.pane {
            (*wp).endpoint = EndpointHandle::NULL;
            (*wp).fd = -1;
        }
        drop(Box::from_raw(close.pane));
    }
    if !close.pipe.is_null() && close.pipe != close.pane {
        #[cfg(soma_internal_resource_probe)]
        crate::runtime::probe::observe_pipe_before_free((*wp).id.get(), window_pane_pipe_queue(wp));
        if (*wp).pipe_endpoint.get() == close.pipe {
            (*wp).pipe_endpoint = EndpointHandle::NULL;
            (*wp).pipe_fd = -1;
        }
        drop(Box::from_raw(close.pipe));
    }
}

unsafe fn window_pane_lifecycle_step(
    wp: *mut window_pane,
    io: &mut IoContext<'_>,
) -> Option<PaneLifecycleCompletion> {
    let Some(pending) = (*wp).pending_lifecycle.as_mut() else {
        return None;
    };
    if (*wp).key != Some(pending.pane) {
        fatalx(b"pane lifecycle key mismatch\0".as_ptr() as *const ::core::ffi::c_char);
    }

    let close = pending
        .close
        .as_mut()
        .expect("active pane lifecycle must retain its close set");
    let endpoints = close.pointers();
    let step = if close.started {
        poll_close_set(io, &endpoints)
    } else {
        close.started = true;
        begin_close_set(io, &endpoints)
    };
    let (release_endpoints, close_succeeded) = match step {
        Ok(CoreStep::Complete) => (true, true),
        Ok(CoreStep::Pending(_)) => return None,
        Err(error) => {
            if !close.failure_reported {
                eprintln!("pane endpoint close failed: {error:?}");
                close.failure_reported = true;
            }
            if !matches!(
                pending.action.as_ref(),
                Some(PaneCloseAction::PipeClose | PaneCloseAction::PipeCommand(_))
            ) {
                return None;
            }
            match error {
                EndpointCloseError::ContinuationRegistration(_) => (false, false),
                EndpointCloseError::ContinuationFailed(_) | EndpointCloseError::EndpointFailed => {
                    (true, false)
                }
                EndpointCloseError::NullEndpoint
                | EndpointCloseError::InvalidState
                | EndpointCloseError::Resource(_) => return None,
            }
        }
    };

    let close = pending
        .close
        .take()
        .expect("completed pane lifecycle lost its close set");
    let action = pending
        .action
        .take()
        .expect("completed pane lifecycle lost its action");
    Some(PaneLifecycleCompletion {
        pane: wp,
        key: pending.pane,
        close,
        release_endpoints,
        close_succeeded,
        action,
    })
}

unsafe fn window_close_set(w: *mut window) -> WindowCloseSet {
    let mut owners = Vec::new();
    let mut wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        owners.push(WindowCloseOwner {
            pane: (*wp).key.expect("registered pane must have a key"),
            close: PaneCloseSet::from_owner(wp),
        });
        wp = (*wp).entry.tqe_next;
    }
    WindowCloseSet {
        owners,
        started: false,
    }
}

unsafe fn window_finish_close_set(w: *mut window, close: WindowCloseSet) {
    let model = (*w)
        .model
        .expect("registered window must have a model owner");
    for owner in close.owners {
        let pane = model.with_registry(|registry| {
            registry
                .pane_mut(owner.pane)
                .map(|pane| pane as *mut window_pane)
        });
        if let Some(pane) = pane {
            window_pane_finish_close_set(pane, owner.close);
        }
    }
}

unsafe fn window_has_pending_pane_lifecycle(w: *mut window) -> bool {
    let mut wp = (*w).panes.tqh_first;
    while !wp.is_null() {
        if (*wp).pending_lifecycle.is_some() {
            return true;
        }
        wp = (*wp).entry.tqe_next;
    }
    false
}

unsafe fn window_advance_lifecycle(w: *mut window, io: &mut IoContext<'_>) {
    loop {
        let next = window_pending_lifecycle(w).and_then(|pending| pending.queued.pop_front());
        match next {
            Some(WindowQueuedAction::Respawn(request)) => {
                let pending = window_pending_lifecycle(w)
                    .expect("window lifecycle disappeared while advancing");
                pending.respawn = Some(request);
                pending.close = None;
                return;
            }
            Some(WindowQueuedAction::Pane { pane, action }) => {
                let model = (*w)
                    .model
                    .expect("registered window must have a model owner");
                let pane = model.with_registry(|registry| {
                    registry.pane_mut(pane).map(|pane| pane as *mut window_pane)
                });
                if let Some(pane) = pane {
                    let _ = window_pane_enqueue_lifecycle(pane, action);
                } else {
                    match action {
                        PaneCloseAction::Respawn(request) => {
                            let _ = commit_respawn_request(request, io);
                        }
                        PaneCloseAction::PipeCommand(request) => {
                            let _ = cancel_pipe_pane_request(request, io);
                        }
                        PaneCloseAction::ServerDestroy { .. }
                        | PaneCloseAction::FinalFree
                        | PaneCloseAction::PipeClose => {}
                    }
                }
            }
            None => {
                window_clear_pending_lifecycle(w);
                return;
            }
        }
    }
}

unsafe fn window_respawn_lifecycle_step(w: *mut window, io: &mut IoContext<'_>) {
    let Some(pending) = window_pending_lifecycle(w) else {
        return;
    };
    if (*w).key != Some(pending.window) {
        fatalx(b"window lifecycle key mismatch\0".as_ptr() as *const ::core::ffi::c_char);
    }
    if pending.respawn.is_none() || window_has_pending_pane_lifecycle(w) {
        return;
    }
    if pending.close.is_none() {
        pending.close = Some(window_close_set(w));
    }
    let close = pending
        .close
        .as_mut()
        .expect("window respawn must retain its close set");
    let endpoints = close.pointers();
    let step = if close.started {
        poll_close_set(io, &endpoints)
    } else {
        close.started = true;
        begin_close_set(io, &endpoints)
    };
    let Ok(CoreStep::Complete) = step else {
        return;
    };

    let close = pending
        .close
        .take()
        .expect("completed window lifecycle lost its close set");
    let request = pending
        .respawn
        .take()
        .expect("completed window lifecycle lost its respawn request");
    window_finish_close_set(w, close);
    let _ = commit_respawn_request(request, io);
    window_advance_lifecycle(w, io);
}

unsafe fn window_pane_advance_lifecycle(wp: *mut window_pane) {
    let next = (*wp)
        .pending_lifecycle
        .as_mut()
        .and_then(|pending| pending.queued.pop_front());
    if let Some(action) = next {
        let close = action.close_set(wp);
        let pending = (*wp)
            .pending_lifecycle
            .as_mut()
            .expect("pane lifecycle disappeared while advancing");
        pending.close = Some(close);
        pending.action = Some(action);
    } else {
        (*wp).pending_lifecycle = None;
    }
}

unsafe fn window_pane_finish_destroyed_lifecycle(wp: *mut window_pane, io: &mut IoContext<'_>) {
    let pending = (*wp)
        .pending_lifecycle
        .take()
        .expect("destroyed pane lifecycle must remain owner-visible")
        .into_inner();
    for action in pending.queued {
        match action {
            PaneCloseAction::Respawn(request) => {
                let _ = cancel_respawn_request(request, io);
            }
            PaneCloseAction::PipeCommand(request) => {
                let _ = cancel_pipe_pane_request(request, io);
            }
            PaneCloseAction::ServerDestroy { .. }
            | PaneCloseAction::FinalFree
            | PaneCloseAction::PipeClose => {}
        }
    }
    window_pane_finish_destroy(wp);
}

/// Drive pane-owned endpoint close barriers outside the registry borrow.
pub(crate) unsafe fn window_pane_lifecycle_dispatch(io: &mut IoContext<'_>) {
    let model = io.model_handle();
    let window_roots: Vec<_> = (*(&raw const WINDOWS)).values().copied().collect();
    for window in window_roots {
        window_respawn_lifecycle_step(window, io);
    }
    let panes = model.with_registry(|registry| registry.pane_pointers());
    let mut completed = Vec::new();
    for wp in panes {
        if (*wp).flags & PANE_DESTROYED == 0
            && (*wp).pending_lifecycle.is_none()
            && ((*wp).window.is_null() || (*(*wp).window).pending_lifecycle.is_null())
        {
            if let Some(endpoint) = window_pane_endpoint(wp) {
                endpoint.open(io);
            }
            if let Some(endpoint) = window_pane_pipe_endpoint(wp) {
                endpoint.open(io);
            }
        }
        if let Some(completion) = window_pane_lifecycle_step(wp, io) {
            completed.push(completion);
        }
    }
    for completion in completed {
        let still_owned = model.with_registry(|registry| {
            registry.pane(completion.key).is_some_and(|pane| {
                ::core::ptr::eq(pane as *const window_pane, completion.pane.cast_const())
            })
        });
        if !still_owned {
            continue;
        }
        if completion.release_endpoints {
            window_pane_finish_close_set(completion.pane, completion.close);
        }
        let mut destroyed = false;
        match completion.action {
            PaneCloseAction::ServerDestroy { notify } => {
                crate::app::server_fn::server_destroy_pane_after_close(
                    completion.pane,
                    notify as ::core::ffi::c_int,
                );
                destroyed = (*completion.pane).flags & PANE_DESTROYED != 0;
            }
            PaneCloseAction::FinalFree => destroyed = true,
            PaneCloseAction::Respawn(request) => {
                let _ = commit_respawn_request(request, io);
            }
            PaneCloseAction::PipeClose => {
                if completion.close_succeeded && window_pane_destroy_ready(completion.pane) != 0 {
                    crate::app::server_fn::server_destroy_pane_after_close(completion.pane, 1);
                    destroyed = (*completion.pane).flags & PANE_DESTROYED != 0;
                }
            }
            PaneCloseAction::PipeCommand(request) => {
                if !completion.close_succeeded {
                    let _ = fail_pipe_pane_close(request, io);
                } else if window_pane_destroy_ready(completion.pane) != 0 {
                    crate::app::server_fn::server_destroy_pane_after_close(completion.pane, 1);
                    destroyed = (*completion.pane).flags & PANE_DESTROYED != 0;
                    let _ = complete_pipe_pane_request(request, cmd_retval::CMD_RETURN_NORMAL, io);
                } else {
                    let _ = commit_pipe_pane_request(request, completion.pane, io);
                }
            }
        }
        let still_owned = model.with_registry(|registry| {
            registry.pane(completion.key).is_some_and(|pane| {
                ::core::ptr::eq(pane as *const window_pane, completion.pane.cast_const())
            })
        });
        if still_owned && destroyed {
            window_pane_finish_destroyed_lifecycle(completion.pane, io);
        } else if still_owned {
            window_pane_advance_lifecycle(completion.pane);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_set_event(mut wp: *mut window_pane) {
    // Empty panes have parser state but no descriptor or endpoint.
    if (*wp).fd != -1 {
        // The endpoint owns the descriptor from here; `fd` stays as the raw number
        // for ioctl/osdep lookups until the endpoint is retired.
        let descriptor = OwnedFd::from_raw_fd((*wp).fd);
        (*wp).endpoint = EndpointHandle::new(NativeEndpoint::create(
            descriptor,
            ModelLink::Pane((*wp).id),
            true,
            true,
        ));
    }
    (*wp).ictx = input_init(
        (*wp).model.expect("registered pane has no model handle"),
        wp,
        &raw mut (*wp).palette,
        ::core::ptr::null_mut::<client>(),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_clear_resizes(
    mut wp: *mut window_pane,
    mut except: *mut window_pane_resize,
) {
    let mut r: *mut window_pane_resize = ::core::ptr::null_mut::<window_pane_resize>();
    let mut r1: *mut window_pane_resize = ::core::ptr::null_mut::<window_pane_resize>();
    r = (*wp).resize_queue.tqh_first;
    while !r.is_null() && {
        r1 = (*r).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if r != except {
            if !(*r).entry.tqe_next.is_null() {
                (*(*r).entry.tqe_next).entry.tqe_prev = (*r).entry.tqe_prev;
            } else {
                (*wp).resize_queue.tqh_last = (*r).entry.tqe_prev;
            }
            *(*r).entry.tqe_prev = (*r).entry.tqe_next;
            free(r as *mut ::core::ffi::c_void);
        }
        r = r1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_resize(
    mut wp: *mut window_pane,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    let mut r: *mut window_pane_resize = ::core::ptr::null_mut::<window_pane_resize>();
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
    if sx == (*wp).sx && sy == (*wp).sy {
        return;
    }
    screen_write_stop_sync(wp);
    r = xmalloc(::core::mem::size_of::<window_pane_resize>()) as *mut window_pane_resize;
    (*r).sx = sx;
    (*r).sy = sy;
    (*r).osx = (*wp).sx;
    (*r).osy = (*wp).sy;
    (*r).entry.tqe_next = ::core::ptr::null_mut::<window_pane_resize>();
    (*r).entry.tqe_prev = (*wp).resize_queue.tqh_last;
    *(*wp).resize_queue.tqh_last = r;
    (*wp).resize_queue.tqh_last = &raw mut (*r).entry.tqe_next;
    (*wp).sx = sx;
    (*wp).sy = sy;
    log_debug(
        b"%s: %%%u resize %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pane_resize\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).id.get(),
        sx,
        sy,
    );
    screen_resize(
        &raw mut (*wp).base,
        sx,
        sy,
        (*wp).base.saved_grid.is_null() as ::core::ffi::c_int,
    );
    wme = (*wp).modes.tqh_first;
    if !wme.is_null() && (*(*wme).mode).resize.is_some() {
        (*(*wme).mode).resize.expect("non-null function pointer")(wme, sx, sy);
    }
    ep = event_payload_create();
    cmd_find_from_pane(&raw mut fs, wp, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).window,
    );
    event_payload_set_uint(ep, b"width\0".as_ptr() as *const ::core::ffi::c_char, sx);
    event_payload_set_uint(ep, b"height\0".as_ptr() as *const ::core::ffi::c_char, sy);
    event_payload_set_uint(
        ep,
        b"old_width\0".as_ptr() as *const ::core::ffi::c_char,
        (*r).osx,
    );
    event_payload_set_uint(
        ep,
        b"old_height\0".as_ptr() as *const ::core::ffi::c_char,
        (*r).osy,
    );
    events_fire(b"pane-resized\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_set_mode(
    mut wp: *mut window_pane,
    mut swp: *mut window_pane,
    mut mode: *const window_mode,
    mut item: *mut cmdq_item,
    mut fs: *mut cmd_find_state,
    mut args: *mut args,
) -> ::core::ffi::c_int {
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    let mut w: *mut window = (*wp).window;
    let mut name: *const ::core::ffi::c_char = (*mode).name;
    let mut oname: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if !(*wp).modes.tqh_first.is_null() {
        if (*(*wp).modes.tqh_first).mode == mode {
            return 1 as ::core::ffi::c_int;
        }
        if (*(*(*wp).modes.tqh_first).mode).flags & WINDOW_MODE_NO_STACK != 0 {
            window_pane_reset_mode(wp);
        }
    }
    if !(*wp).modes.tqh_first.is_null() {
        oname = (*(*(*wp).modes.tqh_first).mode).name;
    }
    wme = (*wp).modes.tqh_first;
    while !wme.is_null() {
        if (*wme).mode == mode {
            break;
        }
        wme = (*wme).entry.tqe_next;
    }
    if !wme.is_null() {
        if !(*wme).entry.tqe_next.is_null() {
            (*(*wme).entry.tqe_next).entry.tqe_prev = (*wme).entry.tqe_prev;
        } else {
            (*wp).modes.tqh_last = (*wme).entry.tqe_prev;
        }
        *(*wme).entry.tqe_prev = (*wme).entry.tqe_next;
        (*wme).entry.tqe_next = (*wp).modes.tqh_first;
        if !(*wme).entry.tqe_next.is_null() {
            (*(*wp).modes.tqh_first).entry.tqe_prev = &raw mut (*wme).entry.tqe_next;
        } else {
            (*wp).modes.tqh_last = &raw mut (*wme).entry.tqe_next;
        }
        (*wp).modes.tqh_first = wme;
        (*wme).entry.tqe_prev = &raw mut (*wp).modes.tqh_first;
    } else {
        wme = xcalloc(1 as size_t, ::core::mem::size_of::<window_mode_entry>())
            as *mut window_mode_entry;
        (*wme).wp = wp as *mut window_pane;
        (*wme).instance = Some(
            (*wp)
                .model
                .expect("mode pane must have a core owner")
                .allocate_mode_instance()
                .unwrap_or_else(|_| fatalx(b"mode identity exhausted\0".as_ptr().cast())),
        );
        (*wme).swp = swp as *mut window_pane;
        (*wme).mode = mode;
        (*wme).prefix = 1 as u_int;
        (*wme).entry.tqe_next = (*wp).modes.tqh_first;
        if !(*wme).entry.tqe_next.is_null() {
            (*(*wp).modes.tqh_first).entry.tqe_prev = &raw mut (*wme).entry.tqe_next;
        } else {
            (*wp).modes.tqh_last = &raw mut (*wme).entry.tqe_next;
        }
        (*wp).modes.tqh_first = wme;
        (*wme).entry.tqe_prev = &raw mut (*wp).modes.tqh_first;
        (*wme).screen =
            (*(*wme).mode).init.expect("non-null function pointer")(wme, item, fs, args);
        if (*wme).screen.is_null() {
            if !(*wme).entry.tqe_next.is_null() {
                (*(*wme).entry.tqe_next).entry.tqe_prev = (*wme).entry.tqe_prev;
            } else {
                (*wp).modes.tqh_last = (*wme).entry.tqe_prev;
            }
            *(*wme).entry.tqe_prev = (*wme).entry.tqe_next;
            free(wme as *mut ::core::ffi::c_void);
            return 1 as ::core::ffi::c_int;
        }
    }
    (*wme).kill = if !args.is_null() {
        args_has(args, 'k' as u_char)
    } else {
        0 as ::core::ffi::c_int
    };
    (*wp).screen = (*wme).screen;
    (*wp).flags |= PANE_REDRAW | PANE_REDRAWSCROLLBAR | PANE_CHANGED;
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    server_redraw_window_borders((*wp).window);
    server_status_window((*wp).window);
    window_fire_pane_mode_changed(
        b"pane-mode-entered\0".as_ptr() as *const ::core::ffi::c_char,
        wp,
        oname,
        name,
        1 as ::core::ffi::c_int,
    );
    window_fire_pane_mode_changed(
        b"pane-mode-changed\0".as_ptr() as *const ::core::ffi::c_char,
        wp,
        oname,
        name,
        1 as ::core::ffi::c_int,
    );
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_reset_mode(mut wp: *mut window_pane) {
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    let mut next: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    let mut w: *mut window = (*wp).window;
    let mut kill: ::core::ffi::c_int = 0;
    let mut name: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut p: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    if (*wp).modes.tqh_first.is_null() {
        return;
    }
    wme = (*wp).modes.tqh_first;
    p = (*(*wme).mode).name;
    kill = (*wme).kill;
    if !(*wme).entry.tqe_next.is_null() {
        (*(*wme).entry.tqe_next).entry.tqe_prev = (*wme).entry.tqe_prev;
    } else {
        (*wp).modes.tqh_last = (*wme).entry.tqe_prev;
    }
    *(*wme).entry.tqe_prev = (*wme).entry.tqe_next;
    (*(*wme).mode).free.expect("non-null function pointer")(wme);
    free(wme as *mut ::core::ffi::c_void);
    next = (*wp).modes.tqh_first;
    if next.is_null() {
        (*wp).flags &= !PANE_UNSEENCHANGES;
        log_debug(
            b"%s: no next mode\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_pane_reset_mode\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*wp).screen = &raw mut (*wp).base;
    } else {
        log_debug(
            b"%s: next mode is %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_pane_reset_mode\0".as_ptr() as *const ::core::ffi::c_char,
            (*(*next).mode).name,
        );
        (*wp).screen = (*next).screen;
        if (*(*next).mode).resize.is_some() {
            (*(*next).mode).resize.expect("non-null function pointer")(next, (*wp).sx, (*wp).sy);
        }
    }
    name = if next.is_null() {
        ::core::ptr::null::<::core::ffi::c_char>()
    } else {
        (*(*next).mode).name
    };
    (*wp).flags |= PANE_REDRAW | PANE_REDRAWSCROLLBAR | PANE_CHANGED;
    layout_fix_panes(w, ::core::ptr::null_mut::<window_pane>());
    server_redraw_window_borders((*wp).window);
    server_status_window((*wp).window);
    window_fire_pane_mode_changed(
        b"pane-mode-exited\0".as_ptr() as *const ::core::ffi::c_char,
        wp,
        p,
        name,
        0 as ::core::ffi::c_int,
    );
    window_fire_pane_mode_changed(
        b"pane-mode-changed\0".as_ptr() as *const ::core::ffi::c_char,
        wp,
        p,
        name,
        0 as ::core::ffi::c_int,
    );
    if kill != 0 {
        server_kill_pane(wp);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_reset_mode_all(mut wp: *mut window_pane) {
    while !(*wp).modes.tqh_first.is_null() {
        window_pane_reset_mode(wp);
    }
}
unsafe extern "C" fn window_pane_prompt_input_callback(
    mut data: *mut ::core::ffi::c_void,
    mut s: *const ::core::ffi::c_char,
    mut key: prompt_key_result,
) -> prompt_result {
    let mut wpp: *mut window_pane_prompt = data as *mut window_pane_prompt;
    if (*wpp).inputcb.is_some() {
        return (*wpp).inputcb.expect("non-null function pointer")((*wpp).c, (*wpp).data, s, key);
    }
    return prompt_result::PROMPT_CLOSE;
}
unsafe extern "C" fn window_pane_prompt_free_callback(mut data: *mut ::core::ffi::c_void) {
    let mut wpp: *mut window_pane_prompt = data as *mut window_pane_prompt;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    wp = window_pane_find_by_id(PaneId::new((*wpp).wp_id));
    if !wp.is_null() && (*wp).prompt_data == wpp {
        (*wp).prompt_data = ::core::ptr::null_mut::<window_pane_prompt>();
    }
    if (*wpp).freecb.is_some() {
        (*wpp).freecb.expect("non-null function pointer")((*wpp).data);
    }
    free(wpp as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_set_prompt(
    mut wp: *mut window_pane,
    mut c: *mut client,
    mut fs: *mut cmd_find_state,
    mut msg: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
    mut inputcb: status_prompt_input_cb,
    mut freecb: prompt_free_cb,
    mut data: *mut ::core::ffi::c_void,
    mut flags: ::core::ffi::c_int,
    mut r#type: prompt_type,
) {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut pd: prompt_create_data = prompt_create_data {
        core: (*wp).model.expect("prompt pane missing core handle"),
        fs: ::core::ptr::null_mut::<cmd_find_state>(),
        prompt: ::core::ptr::null::<::core::ffi::c_char>(),
        input: ::core::ptr::null::<::core::ffi::c_char>(),
        r#type: prompt_type::PROMPT_TYPE_COMMAND,
        flags: 0,
        style: grid_cell {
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
        },
        command_style: grid_cell {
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
        },
        style_str: ::core::ptr::null::<::core::ffi::c_char>(),
        command_style_str: ::core::ptr::null::<::core::ffi::c_char>(),
        cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        command_cstyle: screen_cursor_style::SCREEN_CURSOR_DEFAULT,
        ccolour: 0,
        command_ccolour: 0,
        cmode: 0,
        command_cmode: 0,
        message_format: ::core::ptr::null::<::core::ffi::c_char>(),
        keys: 0,
        word_separators: ::core::ptr::null::<::core::ffi::c_char>(),
        inputcb: None,
        freecb: None,
        data: ::core::ptr::null_mut::<::core::ffi::c_void>(),
    };
    let mut wpp: *mut window_pane_prompt = ::core::ptr::null_mut::<window_pane_prompt>();
    if !c.is_null() {
        s = (*c).session;
    }
    window_pane_clear_prompt(wp);
    wpp = xcalloc(1 as size_t, ::core::mem::size_of::<window_pane_prompt>())
        as *mut window_pane_prompt;
    (*wpp).wp_id = (*wp).id.get();
    (*wpp).c = c;
    (*wpp).inputcb = inputcb;
    (*wpp).freecb = freecb;
    (*wpp).data = data;
    (*wpp).r#type = r#type;
    memset(
        &raw mut pd as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<prompt_create_data>(),
    );
    prompt_set_options(&raw mut pd, s);
    pd.fs = fs;
    pd.prompt = msg;
    pd.input = input;
    pd.r#type = r#type;
    pd.flags = flags;
    pd.inputcb = Some(
        window_pane_prompt_input_callback
            as unsafe extern "C" fn(
                *mut ::core::ffi::c_void,
                *const ::core::ffi::c_char,
                prompt_key_result,
            ) -> prompt_result,
    ) as prompt_input_cb;
    pd.freecb = Some(
        window_pane_prompt_free_callback as unsafe extern "C" fn(*mut ::core::ffi::c_void) -> (),
    ) as prompt_free_cb;
    pd.data = wpp as *mut ::core::ffi::c_void;
    (*wp).prompt = prompt_create(&raw mut pd);
    (*wp).prompt_data = wpp as *mut window_pane_prompt;
    (*wp).flags |= PANE_REDRAW;
    prompt_incremental_start((*wp).prompt);
    window_fire_pane_prompt(
        b"pane-prompt-opened\0".as_ptr() as *const ::core::ffi::c_char,
        wp,
        r#type,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_clear_prompt(mut wp: *mut window_pane) {
    let mut prompt: *mut prompt = (*wp).prompt;
    let mut wpp: *mut window_pane_prompt = (*wp).prompt_data;
    let mut r#type: prompt_type = prompt_type::PROMPT_TYPE_INVALID;
    if !prompt.is_null() {
        if !wpp.is_null() {
            r#type = (*wpp).r#type;
        }
        (*wp).prompt = ::core::ptr::null_mut::<prompt>();
        prompt_free(prompt);
        (*wp).flags |= PANE_REDRAW;
        if !(*wp).flags & PANE_DESTROYED != 0 {
            window_fire_pane_prompt(
                b"pane-prompt-closed\0".as_ptr() as *const ::core::ffi::c_char,
                wp,
                r#type,
            );
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_has_prompt(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    return !(*wp).prompt.is_null() as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_update_prompt(
    mut wp: *mut window_pane,
    mut msg: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
) {
    if !(*wp).prompt.is_null() {
        prompt_update((*wp).prompt, msg, input);
        (*wp).flags |= PANE_REDRAW;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_prompt_key(
    mut wp: *mut window_pane,
    mut c: *mut client,
    mut key: key_code,
    mut m: *mut mouse_event,
) -> prompt_key_result {
    let mut prompt: *mut prompt = (*wp).prompt;
    let mut wpp: *mut window_pane_prompt = (*wp).prompt_data;
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    let mut wp_id: u_int = (*wp).id.get();
    let mut x: u_int = 0;
    let mut y: u_int = 0;
    let mut py: u_int = 0;
    let mut redraw: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if prompt.is_null() {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    if !wpp.is_null() {
        (*wpp).c = c;
    }
    if key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
        || key & KEYC_MASK_TYPE
            >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && key & KEYC_MASK_TYPE
                <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
    {
        if m.is_null()
            || (*m).b & MOUSE_MASK_BUTTONS as u_int != MOUSE_BUTTON_1 as u_int
            || (*m).b & MOUSE_MASK_DRAG as u_int != 0
            || (*m).b & MOUSE_MASK_BUTTONS as u_int == 3 as u_int
            || cmd_mouse_at(wp, m, &raw mut x, &raw mut y, 0 as ::core::ffi::c_int)
                != 0 as ::core::ffi::c_int
        {
            result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        } else {
            if !c.is_null() && status_at_line(c) == 0 as ::core::ffi::c_int {
                py = 0 as u_int;
            } else {
                py = (*wp).sy.wrapping_sub(1 as u_int);
            }
            if y == py {
                result = prompt_mouse(prompt, x, 0 as u_int, (*wp).sx, &raw mut redraw);
            } else {
                result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
            }
        }
    } else {
        result = prompt_key(prompt, key, &raw mut redraw);
    }
    wp = window_pane_find_by_id(PaneId::new(wp_id));
    if wp.is_null() {
        return result;
    }
    if !wpp.is_null() && (*wp).prompt_data == wpp {
        (*wpp).c = ::core::ptr::null_mut::<client>();
    }
    if std::ptr::addr_eq((*wp).prompt, prompt)
        && (result.0 == prompt_key_result::PROMPT_KEY_CLOSE.0 || prompt_closed(prompt) != 0)
    {
        window_pane_clear_prompt(wp);
    }
    if redraw != 0 || !std::ptr::addr_eq((*wp).prompt, prompt) {
        (*wp).flags |= PANE_REDRAW;
    }
    return result;
}
unsafe extern "C" fn window_pane_copy_paste(
    mut wp: *mut window_pane,
    mut buf: *mut ::core::ffi::c_char,
    mut len: size_t,
) {
    let mut r#loop: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    r#loop = (*(*wp).window).panes.tqh_first;
    while !r#loop.is_null() {
        if r#loop != wp
            && (*r#loop).modes.tqh_first.is_null()
            && (*r#loop).fd != -1 as ::core::ffi::c_int
            && !(*r#loop).flags & PANE_INPUTOFF != 0
            && window_pane_is_visible(r#loop) != 0
            && options_get_number(
                (*r#loop).options,
                b"synchronize-panes\0".as_ptr() as *const ::core::ffi::c_char,
            ) != 0
        {
            log_debug(
                b"%s: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_copy_paste\0".as_ptr() as *const ::core::ffi::c_char,
                len as ::core::ffi::c_int,
                buf,
            );
            window_pane_write_raw(r#loop, buf as *const ::core::ffi::c_void, len);
        }
        r#loop = (*r#loop).entry.tqe_next;
    }
}
unsafe extern "C" fn window_pane_copy_key(mut wp: *mut window_pane, mut key: key_code) {
    let mut r#loop: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    r#loop = (*(*wp).window).panes.tqh_first;
    while !r#loop.is_null() {
        if r#loop != wp
            && (*r#loop).modes.tqh_first.is_null()
            && (*r#loop).fd != -1 as ::core::ffi::c_int
            && !(*r#loop).flags & PANE_INPUTOFF != 0
            && window_pane_is_visible(r#loop) != 0
            && options_get_number(
                (*r#loop).options,
                b"synchronize-panes\0".as_ptr() as *const ::core::ffi::c_char,
            ) != 0
        {
            input_key_pane(r#loop, key, ::core::ptr::null_mut::<mouse_event>());
        }
        r#loop = (*r#loop).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_paste(
    mut wp: *mut window_pane,
    mut key: key_code,
    mut buf: *mut ::core::ffi::c_char,
    mut len: size_t,
) {
    if !(*wp).modes.tqh_first.is_null() {
        return;
    }
    if (*wp).fd == -1 as ::core::ffi::c_int || (*wp).flags & PANE_INPUTOFF != 0 {
        return;
    }
    if key & KEYC_MASK_TYPE
        == (key_code_type::KEYC_TYPE_FUNCTION.0 as ::core::ffi::c_int as ::core::ffi::c_ulonglong)
            << 32 as ::core::ffi::c_int
        && (key & KEYC_MASK_KEY == key_code_special::KEYC_PASTE_START.0 as ::core::ffi::c_ulonglong
            || key & KEYC_MASK_KEY
                == key_code_special::KEYC_PASTE_END.0 as ::core::ffi::c_ulonglong)
        && !(*(*wp).screen).mode & MODE_BRACKETPASTE != 0
    {
        return;
    }
    log_debug(
        b"%s: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pane_paste\0".as_ptr() as *const ::core::ffi::c_char,
        len as ::core::ffi::c_int,
        buf,
    );
    window_pane_write_raw(wp, buf as *const ::core::ffi::c_void, len);
    if options_get_number(
        (*wp).options,
        b"synchronize-panes\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        window_pane_copy_paste(wp, buf, len);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_key(
    mut wp: *mut window_pane,
    mut c: *mut client,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut key: key_code,
    mut m: *mut mouse_event,
) -> ::core::ffi::c_int {
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    if (key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
        || key & KEYC_MASK_TYPE
            >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && key & KEYC_MASK_TYPE
                <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int)
        && m.is_null()
    {
        return -1 as ::core::ffi::c_int;
    }
    wme = (*wp).modes.tqh_first;
    if !wme.is_null() {
        if key & KEYC_MASK_TYPE
            == (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
        {
            return 0 as ::core::ffi::c_int;
        }
        if (*(*wme).mode).key.is_some() && !c.is_null() {
            key &= !KEYC_MASK_FLAGS;
            (*(*wme).mode).key.expect("non-null function pointer")(wme, c, s, wl, key, m);
        }
        return 0 as ::core::ffi::c_int;
    }
    if (*wp).fd == -1 as ::core::ffi::c_int || (*wp).flags & PANE_INPUTOFF != 0 {
        return 0 as ::core::ffi::c_int;
    }
    if input_key_pane(wp, key, m) != 0 as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    if key & KEYC_MASK_KEY == key_code_special::KEYC_MOUSE.0 as ::core::ffi::c_ulonglong
        || key & KEYC_MASK_TYPE
            >= (key_code_type::KEYC_TYPE_MOUSEMOVE.0 as ::core::ffi::c_int
                as ::core::ffi::c_ulonglong)
                << 32 as ::core::ffi::c_int
            && key & KEYC_MASK_TYPE
                <= (key_code_type::KEYC_TYPE_TRIPLECLICK.0 as ::core::ffi::c_int
                    as ::core::ffi::c_ulonglong)
                    << 32 as ::core::ffi::c_int
    {
        return 0 as ::core::ffi::c_int;
    }
    if options_get_number(
        (*wp).options,
        b"synchronize-panes\0".as_ptr() as *const ::core::ffi::c_char,
    ) != 0
    {
        window_pane_copy_key(wp, key);
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_is_visible(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    if !(*(*wp).window).flags & WINDOW_ZOOMED != 0 {
        return 1 as ::core::ffi::c_int;
    }
    return !(*wp).layout_cell.is_null() as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_exited(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    return ((*wp).fd == -1 as ::core::ffi::c_int || (*wp).flags & PANE_EXITED != 0)
        as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_search(
    mut wp: *mut window_pane,
    mut term: *const ::core::ffi::c_char,
    mut regex: ::core::ffi::c_int,
    mut ignore: ::core::ffi::c_int,
) -> u_int {
    let mut s: *mut screen = &raw mut (*wp).base;
    let mut r: regex_t = regex_t {
        buffer: ::core::ptr::null_mut::<re_dfa_t>(),
        allocated: 0,
        used: 0,
        syntax: 0,
        fastmap: ::core::ptr::null_mut::<::core::ffi::c_char>(),
        translate: ::core::ptr::null_mut::<::core::ffi::c_uchar>(),
        re_nsub: 0,
        can_be_null_regs_allocated_fastmap_accurate_no_sub_not_bol_not_eol_newline_anchor: [0; 1],
        c2rust_padding: [0; 7],
    };
    let mut new: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut i: u_int = 0;
    let mut flags: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut found: ::core::ffi::c_int = 0;
    let mut n: size_t = 0;
    if regex == 0 {
        if ignore != 0 {
            flags |= FNM_CASEFOLD;
        }
        xasprintf(
            &raw mut new,
            b"*%s*\0".as_ptr() as *const ::core::ffi::c_char,
            term,
        );
    } else {
        if ignore != 0 {
            flags |= REG_ICASE;
        }
        if regcomp(&raw mut r, term, flags | REG_EXTENDED) != 0 as ::core::ffi::c_int {
            return 0 as u_int;
        }
    }
    i = 0 as u_int;
    while i < (*(*s).grid).sy {
        line = grid_view_string_cells((*s).grid, 0 as u_int, i, (*(*s).grid).sx);
        n = strlen(line);
        while n > 0 as size_t {
            if *(*__ctype_b_loc()).offset(*line.offset(n.wrapping_sub(1 as size_t) as isize)
                as u_char as ::core::ffi::c_int as isize) as ::core::ffi::c_int
                & C2Rust_Unnamed::_ISspace.0 as ::core::ffi::c_int as ::core::ffi::c_ushort
                    as ::core::ffi::c_int
                == 0
            {
                break;
            }
            *line.offset(n.wrapping_sub(1 as size_t) as isize) = '\0' as ::core::ffi::c_char;
            n = n.wrapping_sub(1);
        }
        log_debug(
            b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_pane_search\0".as_ptr() as *const ::core::ffi::c_char,
            line,
        );
        if regex == 0 {
            found = (fnmatch(new, line, flags) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
        } else {
            found = (regexec(
                &raw mut r,
                line,
                0 as size_t,
                ::core::ptr::null_mut::<regmatch_t>(),
                0 as ::core::ffi::c_int,
            ) == 0 as ::core::ffi::c_int) as ::core::ffi::c_int;
        }
        free(line as *mut ::core::ffi::c_void);
        if found != 0 {
            break;
        }
        i = i.wrapping_add(1);
    }
    if regex == 0 {
        free(new as *mut ::core::ffi::c_void);
    } else {
        regfree(&raw mut r);
    }
    if i == (*(*s).grid).sy {
        return 0 as u_int;
    }
    return i.wrapping_add(1 as u_int);
}
unsafe extern "C" fn window_pane_choose_best(
    mut list: *mut *mut window_pane,
    mut size: u_int,
) -> *mut window_pane {
    let mut next: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut best: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut i: u_int = 0;
    if size == 0 as u_int {
        return ::core::ptr::null_mut::<window_pane>();
    }
    best = *list.offset(0isize);
    i = 1 as u_int;
    while i < size {
        next = *list.offset(i as isize);
        if (*next).active_point > (*best).active_point {
            best = next;
        }
        i = i.wrapping_add(1);
    }
    return best;
}
unsafe extern "C" fn window_pane_full_size_offset(
    mut wp: *mut window_pane,
    mut xoff: *mut ::core::ffi::c_int,
    mut yoff: *mut ::core::ffi::c_int,
    mut sx: *mut u_int,
    mut sy: *mut u_int,
) {
    let mut w: *mut window = (*wp).window;
    let mut sb_w: u_int = 0;
    if window_pane_scrollbar_reserve(wp) != 0 {
        sb_w = ((*wp).scrollbar_style.width + (*wp).scrollbar_style.pad) as u_int;
    } else {
        sb_w = 0 as u_int;
    }
    if (*w).sb_pos == PANE_SCROLLBARS_LEFT {
        *xoff = ((*wp).xoff as u_int).wrapping_sub(sb_w) as ::core::ffi::c_int;
        *sx = (*wp).sx.wrapping_add(sb_w);
    } else {
        *xoff = (*wp).xoff;
        *sx = (*wp).sx.wrapping_add(sb_w);
    }
    *yoff = (*wp).yoff;
    *sy = (*wp).sy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_find_up(mut wp: *mut window_pane) -> *mut window_pane {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut next: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut best: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut list: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    let mut edge: ::core::ffi::c_int = 0;
    let mut left: ::core::ffi::c_int = 0;
    let mut right: ::core::ffi::c_int = 0;
    let mut end: ::core::ffi::c_int = 0;
    let mut status: ::core::ffi::c_int = 0;
    let mut found: ::core::ffi::c_int = 0;
    let mut xoff: ::core::ffi::c_int = 0;
    let mut yoff: ::core::ffi::c_int = 0;
    let mut size: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if wp.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    w = (*wp).window as *mut window;
    status = window_get_pane_status(w);
    list = ::core::ptr::null_mut::<*mut window_pane>();
    size = 0 as u_int;
    window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
    edge = yoff;
    if status == PANE_STATUS_TOP {
        if edge == 1 as ::core::ffi::c_int {
            edge = (*w).sy as ::core::ffi::c_int + 1 as ::core::ffi::c_int;
        }
    } else if status == PANE_STATUS_BOTTOM {
        if edge == 0 as ::core::ffi::c_int {
            edge = (*w).sy as ::core::ffi::c_int;
        }
    } else if edge == 0 as ::core::ffi::c_int {
        edge = (*w).sy as ::core::ffi::c_int + 1 as ::core::ffi::c_int;
    }
    left = xoff;
    right = xoff + sx as ::core::ffi::c_int;
    next = (*w).panes.tqh_first;
    while !next.is_null() {
        window_pane_full_size_offset(next, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
        if next != wp {
            if yoff + sy as ::core::ffi::c_int + 1 as ::core::ffi::c_int == edge {
                end = xoff + sx as ::core::ffi::c_int - 1 as ::core::ffi::c_int;
                found = 0 as ::core::ffi::c_int;
                if xoff < left && end > right {
                    found = 1 as ::core::ffi::c_int;
                } else if xoff >= left && xoff <= right {
                    found = 1 as ::core::ffi::c_int;
                } else if end >= left && end <= right {
                    found = 1 as ::core::ffi::c_int;
                }
                if found != 0 {
                    list = xreallocarray(
                        list as *mut ::core::ffi::c_void,
                        size.wrapping_add(1 as u_int) as size_t,
                        ::core::mem::size_of::<*mut window_pane>(),
                    ) as *mut *mut window_pane;
                    let c2rust_fresh18 = size;
                    size = size.wrapping_add(1);
                    *list.offset(c2rust_fresh18 as isize) = next;
                }
            }
        }
        next = (*next).entry.tqe_next;
    }
    best = window_pane_choose_best(list, size);
    free(list as *mut ::core::ffi::c_void);
    return best;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_find_down(mut wp: *mut window_pane) -> *mut window_pane {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut next: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut best: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut list: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    let mut edge: ::core::ffi::c_int = 0;
    let mut left: ::core::ffi::c_int = 0;
    let mut right: ::core::ffi::c_int = 0;
    let mut end: ::core::ffi::c_int = 0;
    let mut status: ::core::ffi::c_int = 0;
    let mut found: ::core::ffi::c_int = 0;
    let mut xoff: ::core::ffi::c_int = 0;
    let mut yoff: ::core::ffi::c_int = 0;
    let mut size: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if wp.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    w = (*wp).window as *mut window;
    status = window_get_pane_status(w);
    list = ::core::ptr::null_mut::<*mut window_pane>();
    size = 0 as u_int;
    window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
    edge = yoff + sy as ::core::ffi::c_int + 1 as ::core::ffi::c_int;
    if status == PANE_STATUS_TOP {
        if edge >= (*w).sy as ::core::ffi::c_int {
            edge = 1 as ::core::ffi::c_int;
        }
    } else if status == PANE_STATUS_BOTTOM {
        if edge >= (*w).sy as ::core::ffi::c_int - 1 as ::core::ffi::c_int {
            edge = 0 as ::core::ffi::c_int;
        }
    } else if edge >= (*w).sy as ::core::ffi::c_int {
        edge = 0 as ::core::ffi::c_int;
    }
    left = (*wp).xoff;
    right = (*wp).xoff + (*wp).sx as ::core::ffi::c_int;
    next = (*w).panes.tqh_first;
    while !next.is_null() {
        window_pane_full_size_offset(next, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
        if next != wp {
            if yoff == edge {
                end = xoff + sx as ::core::ffi::c_int - 1 as ::core::ffi::c_int;
                found = 0 as ::core::ffi::c_int;
                if xoff < left && end > right {
                    found = 1 as ::core::ffi::c_int;
                } else if xoff >= left && xoff <= right {
                    found = 1 as ::core::ffi::c_int;
                } else if end >= left && end <= right {
                    found = 1 as ::core::ffi::c_int;
                }
                if found != 0 {
                    list = xreallocarray(
                        list as *mut ::core::ffi::c_void,
                        size.wrapping_add(1 as u_int) as size_t,
                        ::core::mem::size_of::<*mut window_pane>(),
                    ) as *mut *mut window_pane;
                    let c2rust_fresh19 = size;
                    size = size.wrapping_add(1);
                    *list.offset(c2rust_fresh19 as isize) = next;
                }
            }
        }
        next = (*next).entry.tqe_next;
    }
    best = window_pane_choose_best(list, size);
    free(list as *mut ::core::ffi::c_void);
    return best;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_find_left(mut wp: *mut window_pane) -> *mut window_pane {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut next: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut best: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut list: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    let mut edge: ::core::ffi::c_int = 0;
    let mut top: ::core::ffi::c_int = 0;
    let mut bottom: ::core::ffi::c_int = 0;
    let mut end: ::core::ffi::c_int = 0;
    let mut found: ::core::ffi::c_int = 0;
    let mut xoff: ::core::ffi::c_int = 0;
    let mut yoff: ::core::ffi::c_int = 0;
    let mut size: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if wp.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    w = (*wp).window as *mut window;
    list = ::core::ptr::null_mut::<*mut window_pane>();
    size = 0 as u_int;
    window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
    edge = xoff;
    if edge == 0 as ::core::ffi::c_int {
        edge = (*w).sx as ::core::ffi::c_int + 1 as ::core::ffi::c_int;
    }
    top = yoff;
    bottom = yoff + sy as ::core::ffi::c_int;
    next = (*w).panes.tqh_first;
    while !next.is_null() {
        window_pane_full_size_offset(next, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
        if next != wp {
            if xoff + sx as ::core::ffi::c_int + 1 as ::core::ffi::c_int == edge {
                end = yoff + sy as ::core::ffi::c_int - 1 as ::core::ffi::c_int;
                found = 0 as ::core::ffi::c_int;
                if yoff < top && end > bottom {
                    found = 1 as ::core::ffi::c_int;
                } else if yoff >= top && yoff <= bottom {
                    found = 1 as ::core::ffi::c_int;
                } else if end >= top && end <= bottom {
                    found = 1 as ::core::ffi::c_int;
                }
                if found != 0 {
                    list = xreallocarray(
                        list as *mut ::core::ffi::c_void,
                        size.wrapping_add(1 as u_int) as size_t,
                        ::core::mem::size_of::<*mut window_pane>(),
                    ) as *mut *mut window_pane;
                    let c2rust_fresh20 = size;
                    size = size.wrapping_add(1);
                    *list.offset(c2rust_fresh20 as isize) = next;
                }
            }
        }
        next = (*next).entry.tqe_next;
    }
    best = window_pane_choose_best(list, size);
    free(list as *mut ::core::ffi::c_void);
    return best;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_find_right(mut wp: *mut window_pane) -> *mut window_pane {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut next: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut best: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut list: *mut *mut window_pane = ::core::ptr::null_mut::<*mut window_pane>();
    let mut edge: ::core::ffi::c_int = 0;
    let mut top: ::core::ffi::c_int = 0;
    let mut bottom: ::core::ffi::c_int = 0;
    let mut end: ::core::ffi::c_int = 0;
    let mut found: ::core::ffi::c_int = 0;
    let mut xoff: ::core::ffi::c_int = 0;
    let mut yoff: ::core::ffi::c_int = 0;
    let mut size: u_int = 0;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    if wp.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    w = (*wp).window as *mut window;
    list = ::core::ptr::null_mut::<*mut window_pane>();
    size = 0 as u_int;
    window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
    edge = xoff + sx as ::core::ffi::c_int + 1 as ::core::ffi::c_int;
    if edge >= (*w).sx as ::core::ffi::c_int {
        edge = 0 as ::core::ffi::c_int;
    }
    top = (*wp).yoff;
    bottom = (*wp).yoff + (*wp).sy as ::core::ffi::c_int;
    next = (*w).panes.tqh_first;
    while !next.is_null() {
        window_pane_full_size_offset(next, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
        if next != wp {
            if xoff == edge {
                end = yoff + sy as ::core::ffi::c_int - 1 as ::core::ffi::c_int;
                found = 0 as ::core::ffi::c_int;
                if yoff < top && end > bottom {
                    found = 1 as ::core::ffi::c_int;
                } else if yoff >= top && yoff <= bottom {
                    found = 1 as ::core::ffi::c_int;
                } else if end >= top && end <= bottom {
                    found = 1 as ::core::ffi::c_int;
                }
                if found != 0 {
                    list = xreallocarray(
                        list as *mut ::core::ffi::c_void,
                        size.wrapping_add(1 as u_int) as size_t,
                        ::core::mem::size_of::<*mut window_pane>(),
                    ) as *mut *mut window_pane;
                    let c2rust_fresh21 = size;
                    size = size.wrapping_add(1);
                    *list.offset(c2rust_fresh21 as isize) = next;
                }
            }
        }
        next = (*next).entry.tqe_next;
    }
    best = window_pane_choose_best(list, size);
    free(list as *mut ::core::ffi::c_void);
    return best;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_stack_push(
    mut stack: *mut window_panes,
    mut wp: *mut window_pane,
) {
    if !wp.is_null() {
        window_pane_stack_remove(stack, wp);
        (*wp).sentry.tqe_next = (*stack).tqh_first;
        if !(*wp).sentry.tqe_next.is_null() {
            (*(*stack).tqh_first).sentry.tqe_prev = &raw mut (*wp).sentry.tqe_next;
        } else {
            (*stack).tqh_last = &raw mut (*wp).sentry.tqe_next;
        }
        (*stack).tqh_first = wp;
        (*wp).sentry.tqe_prev = &raw mut (*stack).tqh_first;
        (*wp).flags |= PANE_VISITED;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_stack_remove(
    mut stack: *mut window_panes,
    mut wp: *mut window_pane,
) {
    if !wp.is_null() && (*wp).flags & PANE_VISITED != 0 {
        if !(*wp).sentry.tqe_next.is_null() {
            (*(*wp).sentry.tqe_next).sentry.tqe_prev = (*wp).sentry.tqe_prev;
        } else {
            (*stack).tqh_last = (*wp).sentry.tqe_prev;
        }
        *(*wp).sentry.tqe_prev = (*wp).sentry.tqe_next;
        (*wp).flags &= !PANE_VISITED;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_clear_flags(mut wl: *mut winlink) {
    let mut r#loop: *mut winlink = ::core::ptr::null_mut::<winlink>();
    (*(*wl).window).flags &= !WINDOW_ALERTFLAGS;
    r#loop = (*(*wl).window).winlinks.tqh_first as *mut winlink;
    while !r#loop.is_null() {
        if (*r#loop).flags & WINLINK_ALERTFLAGS != 0 as ::core::ffi::c_int {
            (*r#loop).flags &= !WINLINK_ALERTFLAGS;
            server_status_session((*r#loop).session);
        }
        r#loop = (*r#loop).wentry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_shuffle_up(
    mut s: *mut session,
    mut wl: *mut winlink,
    mut before: ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    let mut idx: ::core::ffi::c_int = 0;
    let mut last: ::core::ffi::c_int = 0;
    if wl.is_null() {
        return -1 as ::core::ffi::c_int;
    }
    if before != 0 {
        idx = (*wl).idx;
    } else {
        idx = (*wl).idx + 1 as ::core::ffi::c_int;
    }
    last = idx;
    while last < INT_MAX {
        if winlink_find_by_index(&raw mut (*s).windows, last).is_null() {
            break;
        }
        last += 1;
    }
    if last == INT_MAX {
        return -1 as ::core::ffi::c_int;
    }
    while last > idx {
        wl = winlink_find_by_index(&raw mut (*s).windows, last - 1 as ::core::ffi::c_int);
        winlinks_RB_REMOVE(&raw mut (*s).windows, wl);
        (*wl).idx += 1;
        winlinks_RB_INSERT(&raw mut (*s).windows, wl);
        last -= 1;
    }
    return idx;
}
unsafe fn window_pane_input_callback(
    core: crate::app::core::CoreHandle,
    mut c: *mut client,
    _path: *const ::core::ffi::c_char,
    mut error: ::core::ffi::c_int,
    mut closed: ::core::ffi::c_int,
    buffer: &[u8],
    mut data: *mut ::core::ffi::c_void,
) -> usize {
    let mut cdata: *mut window_pane_input_data = data as *mut window_pane_input_data;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let len = buffer.len();
    wp = window_pane_find_by_id(PaneId::new((*cdata).wp));
    if (*cdata).file.is_some() && (wp.is_null() || (*c).flags & CLIENT_DEAD as uint64_t != 0) {
        if wp.is_null() {
            (*c).retval = 1 as ::core::ffi::c_int;
            (*c).flags |= CLIENT_EXIT as uint64_t;
        }
        file_cancel(
            core,
            (*cdata).file.expect("pane input file key disappeared"),
        );
    } else if (*cdata).file.is_none() || closed != 0 || error != 0 as ::core::ffi::c_int {
        cmdq_continue((*cdata).item);
        server_client_unref(c);
        drop(Box::from_raw(cdata));
    } else {
        input_parse_buffer(wp, buffer.as_ptr().cast_mut(), len);
    }
    len
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_start_input(
    mut wp: *mut window_pane,
    mut item: *mut cmdq_item,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut c: *mut client = cmdq_get_client(item);
    let mut cdata: *mut window_pane_input_data = ::core::ptr::null_mut::<window_pane_input_data>();
    if !(*wp).flags & PANE_EMPTY != 0 {
        *cause = xstrdup(b"pane is not empty\0".as_ptr() as *const ::core::ffi::c_char);
        return -1 as ::core::ffi::c_int;
    }
    if (*c).flags & (CLIENT_DEAD | CLIENT_EXITED) as uint64_t != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if !(*c).session.is_null() {
        return 1 as ::core::ffi::c_int;
    }
    cdata = Box::into_raw(Box::new(window_pane_input_data {
        item,
        wp: (*wp).id.get(),
        file: None,
    }));
    let core = (*c)
        .core_handle
        .expect("pane input client missing core handle");
    (*cdata).file = file_read(
        core,
        c,
        b"-\0".as_ptr() as *const ::core::ffi::c_char,
        Some(window_pane_input_callback),
        cdata as *mut ::core::ffi::c_void,
    );
    (*c).references += 1;
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_new_data(
    mut wp: *mut window_pane,
    mut wpo: *mut window_pane_offset,
    mut size: *mut size_t,
) -> *mut ::core::ffi::c_void {
    let mut used: size_t = (*wpo).used.wrapping_sub((*wp).base_offset);
    let Some(endpoint) = window_pane_endpoint(wp) else {
        *size = 0;
        return ::core::ptr::null_mut();
    };
    let used = used.min(endpoint.ingress.len());
    *size = endpoint.ingress.len().wrapping_sub(used);
    return endpoint.ingress.as_mut_ptr().add(used) as *mut ::core::ffi::c_void;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_update_used_data(
    mut wp: *mut window_pane,
    mut wpo: *mut window_pane_offset,
    mut size: size_t,
) {
    let mut used: size_t = (*wpo).used.wrapping_sub((*wp).base_offset);
    let available = window_pane_input_len(wp).wrapping_sub(used);
    if size > available {
        size = available;
    }
    (*wpo).used = (*wpo).used.wrapping_add(size);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_default_cursor(mut wp: *mut window_pane) {
    screen_set_default_cursor((*wp).screen, (*wp).options);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_mode(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    if !(*wp).modes.tqh_first.is_null() {
        if (*(*wp).modes.tqh_first).mode == &raw const window_copy_mode {
            return WINDOW_PANE_COPY_MODE;
        }
        if (*(*wp).modes.tqh_first).mode == &raw const window_view_mode {
            return WINDOW_PANE_VIEW_MODE;
        }
    }
    return WINDOW_PANE_NO_MODE;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_show_scrollbar(
    mut wp: *mut window_pane,
) -> ::core::ffi::c_int {
    let mut w: *mut window = (*wp).window;
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    if !(*wp).base.saved_grid.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    if (*w).flags & WINDOW_ZOOMED != 0 && !(*w).active.is_null() {
        wme = (*(*w).active).modes.tqh_first;
        if !wme.is_null() && (*(*wme).mode).flags & WINDOW_MODE_HIDE_SCROLLBARS != 0 {
            return 0 as ::core::ffi::c_int;
        }
    }
    if (*w).sb == PANE_SCROLLBARS_ALWAYS
        || (*w).sb == PANE_SCROLLBARS_AUTOHIDE
        || (*w).sb == PANE_SCROLLBARS_MODAL && window_pane_mode(wp) != WINDOW_PANE_NO_MODE
    {
        return 1 as ::core::ffi::c_int;
    }
    return 0 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_reserve(
    mut wp: *mut window_pane,
) -> ::core::ffi::c_int {
    if window_pane_show_scrollbar(wp) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    return ((*(*wp).window).sb == PANE_SCROLLBARS_ALWAYS) as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_overlay(
    mut wp: *mut window_pane,
) -> ::core::ffi::c_int {
    if window_pane_show_scrollbar(wp) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    return window_pane_scrollbar_auto_hide(wp);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_visible(
    mut wp: *mut window_pane,
) -> ::core::ffi::c_int {
    if window_pane_show_scrollbar(wp) == 0 {
        return 0 as ::core::ffi::c_int;
    }
    if window_pane_scrollbar_auto_hide(wp) == 0 {
        return 1 as ::core::ffi::c_int;
    }
    return (*wp).sb_auto_visible;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_start_timer(mut wp: *mut window_pane) {
    if window_pane_scrollbar_auto_hide(wp) == 0 || (*wp).sb_auto_visible == 0 {
        return;
    }
    let delay = options_get_number(
        (*(*wp).window).options,
        b"pane-scrollbars-timeout\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    let model = (*wp).model.expect("registered pane has no model handle");
    let key = (*wp).key.expect("registered pane has no model key");
    let order = (*wp)
        .scrollbar_deadline_order
        .expect("registered pane has no scrollbar deadline order");
    model
        .try_arm(
            DeadlineOwner::Pane(key),
            DeadlineKind::PaneScrollbar,
            order,
            tokio::time::Instant::now() + std::time::Duration::from_millis(u64::from(delay)),
        )
        .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_show(
    mut wp: *mut window_pane,
    mut start_timer: ::core::ffi::c_int,
) {
    let mut changed: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if window_pane_scrollbar_auto_hide(wp) == 0 {
        return;
    }
    if window_pane_show_scrollbar(wp) == 0 {
        return;
    }
    if (*wp).sb_auto_visible == 0 {
        (*wp).sb_auto_visible = 1 as ::core::ffi::c_int;
        changed = 1 as ::core::ffi::c_int;
    }
    let model = (*wp).model.expect("registered pane has no model handle");
    let key = (*wp).key.expect("registered pane has no model key");
    model.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar);
    if start_timer != 0 {
        window_pane_scrollbar_start_timer(wp);
    }
    if changed != 0 {
        window_pane_scrollbar_redraw_visibility(wp);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_hide(mut wp: *mut window_pane) {
    let model = (*wp).model.expect("registered pane has no model handle");
    let key = (*wp).key.expect("registered pane has no model key");
    model.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar);
    (*wp).sb_auto_hover = 0 as ::core::ffi::c_int;
    if (*wp).sb_auto_visible == 0 {
        return;
    }
    (*wp).sb_auto_visible = 0 as ::core::ffi::c_int;
    window_pane_scrollbar_redraw_visibility(wp);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_bg(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    let mut c: ::core::ffi::c_int = 0;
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
    c = window_pane_get_bg_control_client(wp);
    if c == -1 as ::core::ffi::c_int {
        tty_default_colours(&raw mut defaults, wp, ::core::ptr::null_mut::<u_int>());
        if defaults.bg == 8 as ::core::ffi::c_int || defaults.bg == 9 as ::core::ffi::c_int {
            c = window_get_bg_client(wp);
        } else {
            c = defaults.bg;
        }
    }
    return c;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_get_bg_client(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    let mut w: *mut window = (*wp).window;
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        if (*r#loop).flags & CLIENT_UNATTACHEDFLAGS as uint64_t == 0 {
            if !((*r#loop).session.is_null() || session_has((*r#loop).session, w) == 0) {
                if (*r#loop).tty.bg != -1 as ::core::ffi::c_int {
                    return (*r#loop).tty.bg;
                }
            }
        }
        r#loop = (*r#loop).entry.tqe_next;
    }
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_bg_control_client(
    mut wp: *mut window_pane,
) -> ::core::ffi::c_int {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if (*wp).control_bg == -1 as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
            return (*wp).control_bg;
        }
        c = (*c).entry.tqe_next;
    }
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_fg(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    let mut w: *mut window = (*wp).window;
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        if (*r#loop).flags & CLIENT_UNATTACHEDFLAGS as uint64_t == 0 {
            if !((*r#loop).session.is_null() || session_has((*r#loop).session, w) == 0) {
                if (*r#loop).tty.fg != -1 as ::core::ffi::c_int {
                    return (*r#loop).tty.fg;
                }
            }
        }
        r#loop = (*r#loop).entry.tqe_next;
    }
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_fg_control_client(
    mut wp: *mut window_pane,
) -> ::core::ffi::c_int {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if (*wp).control_fg == -1 as ::core::ffi::c_int {
        return -1 as ::core::ffi::c_int;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).flags & CLIENT_CONTROL as uint64_t != 0 {
            return (*wp).control_fg;
        }
        c = (*c).entry.tqe_next;
    }
    return -1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_theme(mut wp: *mut window_pane) -> client_theme {
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut found_light: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut found_dark: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    if wp.is_null() {
        return client_theme::THEME_UNKNOWN;
    }
    w = (*wp).window as *mut window;
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        if (*r#loop).flags & CLIENT_UNATTACHEDFLAGS as uint64_t == 0 {
            if !((*r#loop).session.is_null() || session_has((*r#loop).session, w) == 0) {
                match (*r#loop).theme {
                    client_theme::THEME_LIGHT => {
                        found_light = 1 as ::core::ffi::c_int;
                    }
                    client_theme::THEME_DARK => {
                        found_dark = 1 as ::core::ffi::c_int;
                    }
                    client_theme::THEME_UNKNOWN | _ => {}
                }
            }
        }
        r#loop = (*r#loop).entry.tqe_next;
    }
    if found_dark != 0 && found_light == 0 {
        return client_theme::THEME_DARK;
    }
    if found_light != 0 && found_dark == 0 {
        return client_theme::THEME_LIGHT;
    }
    return colour_totheme(window_pane_get_bg(wp));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_send_theme_update(mut wp: *mut window_pane) {
    let mut theme: client_theme = client_theme::THEME_UNKNOWN;
    if wp.is_null() || window_pane_exited(wp) != 0 {
        return;
    }
    if !(*wp).flags & PANE_THEMECHANGED != 0 {
        return;
    }
    if !(*(*wp).screen).mode & MODE_THEME_UPDATES != 0 {
        return;
    }
    theme = window_pane_get_theme(wp);
    if theme.0 == (*wp).last_theme.0 {
        return;
    }
    (*wp).last_theme = theme;
    (*wp).flags &= !PANE_THEMECHANGED;
    match theme {
        client_theme::THEME_LIGHT => {
            log_debug(
                b"%s: %%%u light theme\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_send_theme_update\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp).id.get(),
            );
            window_pane_write(wp, b"\x1B[?997;2n");
        }
        client_theme::THEME_DARK => {
            log_debug(
                b"%s: %%%u dark theme\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_send_theme_update\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp).id.get(),
            );
            window_pane_write(wp, b"\x1B[?997;1n");
        }
        client_theme::THEME_UNKNOWN => {
            log_debug(
                b"%s: %%%u unknown theme\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_send_theme_update\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp).id.get(),
            );
        }
        _ => {}
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_status_get_range(
    mut wp: *mut window_pane,
    mut x: u_int,
    mut y: u_int,
) -> *mut style_range {
    let mut srs: *mut style_ranges = ::core::ptr::null_mut::<style_ranges>();
    let mut line: u_int = 0;
    let mut pane_status: ::core::ffi::c_int = 0;
    if wp.is_null() {
        return ::core::ptr::null_mut::<style_range>();
    }
    srs = &raw mut (*wp).border_status_line.ranges;
    pane_status = window_pane_get_pane_status(wp);
    if pane_status == PANE_STATUS_TOP {
        line = ((*wp).yoff - 1 as ::core::ffi::c_int) as u_int;
    } else if pane_status == PANE_STATUS_BOTTOM {
        line = ((*wp).yoff as u_int).wrapping_add((*wp).sy);
    }
    if pane_status == PANE_STATUS_OFF || line != y {
        return ::core::ptr::null_mut::<style_range>();
    }
    return style_ranges_get_range(
        srs,
        x.wrapping_sub((*wp).xoff as u_int).wrapping_sub(2 as u_int),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_get_pane_lines(mut w: *mut window) -> pane_lines {
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    oo = (*w).options;
    return pane_lines(options_get_number(
        oo,
        b"pane-border-lines\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_uint);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_pane_lines(mut wp: *mut window_pane) -> pane_lines {
    let mut oo: *mut options = ::core::ptr::null_mut::<options>();
    if window_pane_is_floating(wp) == 0 {
        oo = (*(*wp).window).options;
    } else {
        oo = (*wp).options;
    }
    return pane_lines(options_get_number(
        oo,
        b"pane-border-lines\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_uint);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_get_pane_status(mut w: *mut window) -> ::core::ffi::c_int {
    let mut status: ::core::ffi::c_int = 0;
    status = options_get_number(
        (*w).options,
        b"pane-border-status\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    if status == PANE_STATUS_TOP_FLOATING || status == PANE_STATUS_BOTTOM_FLOATING {
        return PANE_STATUS_OFF;
    }
    return status;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_pane_status(
    mut wp: *mut window_pane,
) -> ::core::ffi::c_int {
    let mut wme: *mut window_mode_entry = ::core::ptr::null_mut::<window_mode_entry>();
    let mut status: ::core::ffi::c_int = 0;
    wme = (*wp).modes.tqh_first;
    if !wme.is_null()
        && (*(*wme).mode).flags & WINDOW_MODE_HIDE_PANE_STATUS != 0
        && (*wp).flags & PANE_ZOOMED != 0
    {
        return PANE_STATUS_OFF;
    }
    if window_pane_is_floating(wp) == 0 {
        return window_get_pane_status((*wp).window);
    }
    if window_pane_get_pane_lines(wp).0 == pane_lines::PANE_LINES_NONE.0 {
        return PANE_STATUS_OFF;
    }
    status = options_get_number(
        (*wp).options,
        b"pane-border-status\0".as_ptr() as *const ::core::ffi::c_char,
    ) as ::core::ffi::c_int;
    if status == PANE_STATUS_TOP_FLOATING {
        return PANE_STATUS_TOP;
    }
    if status == PANE_STATUS_BOTTOM_FLOATING {
        return PANE_STATUS_BOTTOM;
    }
    return status;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_is_floating(mut wp: *mut window_pane) -> ::core::ffi::c_int {
    let mut lc: *mut layout_cell = (*wp).layout_cell;
    if lc.is_null() || (*lc).flags & LAYOUT_CELL_FLOATING == 0 as ::core::ffi::c_int {
        return 0 as ::core::ffi::c_int;
    }
    return 1 as ::core::ffi::c_int;
}
