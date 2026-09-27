use std::ffi::{CStr, CString};
use std::os::fd::{AsRawFd, OwnedFd};
use std::{mem, ptr};

use crate::app::core::DeferredFree;
use crate::app::driver::{CoreStep, IoContext};
use crate::app::endpoint::{
    EndpointCloseError, EndpointEvent, EndpointHandle, NativeEndpoint, begin_close_set, poll_close_set,
};
use crate::app::file::{file_cancel, file_read};
use crate::app::server::{clients as server_clients, marked_pane_state};
use crate::app::server_client::server_client_unref;
pub use crate::app::server_client::{client, client_theme, prompt};
use crate::app::server_fn::{
    server_destroy_pane, server_kill_pane, server_redraw_window, server_redraw_window_borders,
    server_status_session, server_status_window,
};
use crate::command::cmd::{CmdFlow, cmd_mouse_at};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_from_pane, cmd_find_from_window};
use crate::command::cmd_pipe_pane::{
    OwnedPipePaneRequest, cancel_pipe_pane_request, commit_pipe_pane_request, complete_pipe_pane_request,
    fail_pipe_pane_close,
};
use crate::command::cmd_queue::cmdq_get_client;
use crate::config::options::OptionStore;
use crate::config::options::{OptionParent, options_create, options_free, options_get_number};
use crate::mux::alerts::alerts_queue;
use crate::mux::layout::{layout_assign_pane, layout_fix_panes, layout_floating_pane, layout_free, layout_init};
use crate::mux::model::{ClientFileKey, LayoutNodeKey, ModelHandle, PaneKey, SessionKey, WinLinkKey, WindowKey};
pub use crate::mux::session::session;
use crate::mux::session::session_has;
use crate::mux::spawn::{
    OwnedRespawnRequest, cancel_respawn_request, commit_respawn_request, spawn_editor_finish,
};
use crate::mux::{PaneId, WindowId};
use crate::platform::libc_bindings::strtonum;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;
use crate::runtime::slots::GenerationalSlots;
pub use crate::terminal::grid::Cell;
use crate::terminal::grid::grid_cells_look_equal;
pub use crate::terminal::screen::{CursorStyle, Screen};
use crate::terminal::screen::{
    ScreenMode, screen_free, screen_init, screen_resize, screen_set_default_cursor, screen_set_title,
};
use crate::terminal::style::{
    Style, pane_scrollbar_style, style_ranges_free, style_ranges_get_range, style_ranges_init,
};
pub use crate::terminal::style::{format_tree, style_line_entry, style_range, style_ranges};
use crate::terminal::tty::{tty_default_colours, tty_update_window_offset};
use crate::terminal::tty_keys::MouseEvent;
use crate::ui::status::status_at_line;
pub use crate::ui::status::status_prompt_input_cb;
use std::collections::{BTreeMap, VecDeque};
use std::ops::Bound;

use crate::command::arguments::Args;
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::mux::spawn::spawn_editor_state;
pub use crate::terminal::input::InputParser;
use crate::terminal::input::{input_init, input_parse_buffer, input_parse_pane};
use crate::terminal::input_keys::input_key_pane;
use crate::terminal::screen_write::{screen_write_clear_dirty, screen_write_stop_sync};
pub use crate::ui::menu::menu_data;
use crate::ui::menu::{menu_destroy, menu_resize};
use crate::ui::prompt::PromptCallbacks;
use crate::ui::prompt::{
    prompt_closed, prompt_create, prompt_free, prompt_incremental_start, prompt_key, prompt_mouse,
    prompt_set_options, prompt_update,
};
pub use crate::ui::prompt::{prompt_create_data, prompt_key_result, prompt_type};
use crate::ui::screen_redraw::redraw_invalidate_scene;

use crate::control::control_write_output;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_int, event_payload_set_pane, event_payload_set_string,
    event_payload_set_target, event_payload_set_uint, event_payload_set_window,
};
use crate::events::{events_fire, events_fire_pane, events_fire_window};

use crate::app::log::{fatal, fatalx, log_debug};
use crate::app::server::{server_check_marked, server_clear_marked};
use crate::app::tmux::{clean_name, global_options};
use crate::command::arguments::args_has;
use crate::command::cmd_queue::cmdq_continue;
use crate::platform::xmalloc::{xasprintf, xmalloc, xreallocarray, xstrdup};
use crate::terminal::colour::{AnsiColour, Colour, ColourPalette};
use crate::terminal::grid_view::grid_view_string_cells;
use crate::ui::prompt::prompt_type_string;
use crate::ui::window_copy::{window_copy_mode, window_view_mode};

unsafe fn allocate_owner_deadline_order(model: ModelHandle) -> DeadlineDispatchOrder {
    model
        .allocate_deadline_order()
        .unwrap_or_else(|_| {
            fatalx(
                b"out of memory\0"
                    .as_ptr()
                    .cast(),
            )
        })
}
pub use crate::config::key_string::Key;
use crate::config::key_string::KeyType;
pub use crate::platform::libc_bindings::CTypeMask as C2Rust_Unnamed;
use crate::platform::libc_bindings::{
    __ctype_b_loc, fnmatch, free, gethostname, gettimeofday, ioctl, regcomp, regexec, regfree, strcasecmp,
    strlen,
};
pub use crate::platform::libc_bindings::{
    FIONREAD, FNM_CASEFOLD, INT_MAX, REG_EXTENDED, REG_ICASE, TIOCSWINSZ, UINT_MAX, regex_t, timeval, winsize,
};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct visible_ranges {
    pub ranges: *mut visible_range,
    pub used: u32,
    pub size: u32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct visible_range {
    pub px: u32,
    pub nx: u32,
}
/// Session-owned links ordered by window index.
pub type winlinks = BTreeMap<i32, WinLinkKey>;
pub struct winlink {
    pub idx: i32,
    pub(crate) model: ModelHandle,
    pub(crate) key: Option<WinLinkKey>,
    pub(crate) session: SessionKey,
    pub(crate) window_key: Option<WindowKey>,
    pub flags: i32,
}

impl winlink {
    /// Returns the window currently linked by this winlink.
    #[inline]
    pub fn window(&self) -> *mut window {
        let Some(key) = self.window_key else {
            return ptr::null_mut();
        };
        // SAFETY: a registered winlink's handle names the live core; the lookup neither re-enters the
        // registry nor keeps a reference past the closure.
        unsafe {
            self.model
                .with_registry(|registry| {
                    registry
                        .window(key)
                        .map_or(ptr::null_mut(), |window| (window as *const window).cast_mut())
                })
        }
    }

    /// Assigns the window without changing link ownership or list membership.
    #[inline]
    pub fn assign_window(&mut self, window: &window) {
        self.window_key = window.key;
    }

    /// Returns the session that owns this winlink.
    #[inline]
    pub fn session(&self) -> *mut session {
        let key = self.session;
        // SAFETY: a registered winlink's handle names the live core; the lookup neither re-enters the
        // registry nor keeps a reference past the closure.
        unsafe {
            self.model
                .with_registry(|registry| {
                    registry
                        .session(key)
                        .map_or(ptr::null_mut(), |session| (session as *const session).cast_mut())
                })
        }
    }

    /// Assigns the winlink's owning session.
    #[inline]
    pub fn set_session(&mut self, session: &session) {
        self.session = session
            .key
            .expect("registered session must have a key");
    }
}

pub struct window {
    pub id: WindowId,
    pub(crate) model: Option<ModelHandle>,
    pub(crate) key: Option<WindowKey>,
    pub(crate) destroyed: bool,
    pending_lifecycle: *mut ::core::ffi::c_void,
    pub latest: *mut ::core::ffi::c_void,
    pub name: *mut ::core::ffi::c_char,
    pub(crate) name_deadline_order: Option<DeadlineDispatchOrder>,
    pub name_time: timeval,
    pub(crate) silence_deadline_order: Option<DeadlineDispatchOrder>,
    pub(crate) offset_deadline_order: Option<DeadlineDispatchOrder>,
    pub activity_time: timeval,
    pub creation_time: timeval,
    active: Option<PaneKey>,
    modal: Option<PaneKey>,
    modal_last: Option<PaneKey>,
    was_zoomed: Option<PaneKey>,
    pub last_panes: Vec<PaneKey>,
    pub z_order: Vec<PaneKey>,
    pub panes: Vec<PaneKey>,
    pub lastlayout: i32,
    pub layout: LayoutTree,
    pub layout_root: Option<LayoutNodeKey>,
    pub saved_layout_root: Option<LayoutNodeKey>,
    pub old_layout: *mut ::core::ffi::c_char,
    pub sx: u32,
    pub sy: u32,
    pub manual_sx: u32,
    pub manual_sy: u32,
    pub xpixel: u32,
    pub ypixel: u32,
    pub new_sx: u32,
    pub new_sy: u32,
    pub new_xpixel: u32,
    pub new_ypixel: u32,
    pub redraw_scene_generation: u64,
    pub menu: *mut menu_data,
    pub menu_last_px: u32,
    pub menu_last_py: u32,
    pub last_new_pane_x: u32,
    pub last_new_pane_y: u32,
    pub sb: i32,
    pub sb_pos: i32,
    pub inside_cell: Cell,
    pub outside_cell: Cell,
    pub flags: i32,
    pub alerts_queued: i32,
    pub alerts_entry: C2Rust_Unnamed_22,
    pub options: *mut OptionStore,
    pub winlinks: Vec<WinLinkKey>,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_22 {
    pub tqe_next: *mut window,
    pub tqe_prev: *mut *mut window,
}

impl window {
    #[inline]
    pub(crate) fn layout_root(&self) -> Option<LayoutNodeKey> {
        self.layout_root
    }

    #[inline]
    pub(crate) fn set_layout_root(&mut self, root: Option<LayoutNodeKey>) {
        self.layout_root = root;
    }

    #[inline]
    pub(crate) fn saved_layout_root(&self) -> Option<LayoutNodeKey> {
        self.saved_layout_root
    }

    #[inline]
    pub(crate) fn set_saved_layout_root(&mut self, root: Option<LayoutNodeKey>) {
        self.saved_layout_root = root;
    }

    // Resolve through pane storage, not window membership: teardown may retain a detached pane.
    fn selected_pane(&self, key: Option<PaneKey>) -> *mut window_pane {
        let Some(key) = key else {
            return ptr::null_mut();
        };
        let model = self
            .model
            .expect("registered window must have a model owner");
        // SAFETY: a registered window's handle names the live core; the lookup neither re-enters the
        // registry nor keeps a reference past the closure.
        unsafe {
            model.with_registry(|registry| {
                registry
                    .pane(key)
                    .map_or(ptr::null_mut(), |pane| (pane as *const window_pane).cast_mut())
            })
        }
    }

    /// Returns the selected pane, including one retained after detachment.
    #[inline]
    pub fn active(&self) -> *mut window_pane {
        self.selected_pane(self.active)
    }

    /// Updates only the selection; notification and focus are handled by window_set_active_pane.
    #[inline]
    pub fn set_active(&mut self, pane: Option<&window_pane>) {
        self.active = pane.map(window_pane::model_key);
    }

    /// Returns the modal pane while its storage is retained.
    #[inline]
    pub fn modal(&self) -> *mut window_pane {
        self.selected_pane(self.modal)
    }

    /// Updates the modal selection without changing focus or ordering.
    #[inline]
    pub fn set_modal(&mut self, pane: Option<&window_pane>) {
        self.modal = pane.map(window_pane::model_key);
    }

    /// Returns the previously selected pane of the modal window.
    #[inline]
    pub fn modal_last(&self) -> *mut window_pane {
        self.selected_pane(self.modal_last)
    }

    /// Records the previously selected pane of the modal window.
    #[inline]
    pub fn set_modal_last(&mut self, pane: Option<&window_pane>) {
        self.modal_last = pane.map(window_pane::model_key);
    }

    /// Returns the saved zoom target while its storage is retained.
    #[inline]
    pub fn was_zoomed(&self) -> *mut window_pane {
        self.selected_pane(self.was_zoomed)
    }

    /// Records the pane to restore when zoom is popped.
    #[inline]
    pub fn set_was_zoomed(&mut self, pane: Option<&window_pane>) {
        self.was_zoomed = pane.map(window_pane::model_key);
    }
}

unsafe fn window_list_pane(window: *mut window, key: Option<PaneKey>) -> *mut window_pane {
    let Some(key) = key else {
        return ptr::null_mut();
    };
    let window = &*window;
    if !window
        .panes
        .contains(&key)
    {
        return ptr::null_mut();
    }
    window.selected_pane(Some(key))
}

unsafe fn window_list_neighbor(
    window: *mut window,
    order: &[PaneKey],
    pane: *mut window_pane,
    forward: bool,
) -> *mut window_pane {
    let key = (*pane)
        .key
        .expect("ordered pane must have a key");
    let Some(index) = order
        .iter()
        .position(|candidate| *candidate == key)
    else {
        return ptr::null_mut();
    };
    let neighbor = if forward {
        order
            .get(index + 1)
            .copied()
    } else if index > 0 {
        Some(order[index - 1])
    } else {
        None
    };
    window_list_pane(window, neighbor)
}

/// Returns the first pane in index order.
#[inline]
pub unsafe fn window_pane_first(window: *mut window) -> *mut window_pane {
    window_list_pane(
        window,
        (*window)
            .panes
            .first()
            .copied(),
    )
}

/// Returns the last pane in index order.
#[inline]
pub unsafe fn window_pane_last(window: *mut window) -> *mut window_pane {
    window_list_pane(
        window,
        (*window)
            .panes
            .last()
            .copied(),
    )
}

/// Returns the next pane in index order before a callback changes membership.
#[inline]
pub unsafe fn window_pane_next(window: *mut window, pane: *mut window_pane) -> *mut window_pane {
    window_list_neighbor(window, &(*window).panes, pane, true)
}

/// Returns the preceding pane in index order.
#[inline]
pub unsafe fn window_pane_previous(window: *mut window, pane: *mut window_pane) -> *mut window_pane {
    window_list_neighbor(window, &(*window).panes, pane, false)
}

/// Returns the first pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_zfirst(window: *mut window) -> *mut window_pane {
    window_list_pane(
        window,
        (*window)
            .z_order
            .first()
            .copied(),
    )
}

/// Returns the last pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_zlast(window: *mut window) -> *mut window_pane {
    window_list_pane(
        window,
        (*window)
            .z_order
            .last()
            .copied(),
    )
}

/// Returns the next pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_znext(window: *mut window, pane: *mut window_pane) -> *mut window_pane {
    window_list_neighbor(window, &(*window).z_order, pane, true)
}

/// Returns the preceding pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_zprevious(window: *mut window, pane: *mut window_pane) -> *mut window_pane {
    window_list_neighbor(window, &(*window).z_order, pane, false)
}

/// Repositions an existing pane in the front-to-back order after removing it.
pub unsafe fn window_pane_z_move(window: *mut window, pane: *mut window_pane, index: usize) {
    let key = (*pane).model_key();
    let order = &mut (*window).z_order;
    let old = order
        .iter()
        .position(|candidate| *candidate == key)
        .expect("pane not in z order");
    order.remove(old);
    order.insert(index.min(order.len()), key);
}

/// Moves a floating pane behind the other floating panes, ahead of tiled panes.
pub unsafe fn window_pane_z_back(window: *mut window, pane: *mut window_pane) {
    let mut index = 0;
    let mut current = window_pane_zfirst(window);
    while !current.is_null() {
        if current != pane {
            if window_pane_is_floating(current) == 0 {
                break;
            }
            index += 1;
        }
        current = window_pane_znext(window, current);
    }
    window_pane_z_move(window, pane, index);
}

/// Returns the most recently active pane in the selection history.
#[inline]
pub unsafe fn window_pane_last_first(window: *mut window) -> *mut window_pane {
    window_list_pane(
        window,
        (*window)
            .last_panes
            .first()
            .copied(),
    )
}

/// Returns the next pane in the selection history.
#[inline]
pub unsafe fn window_pane_last_next(window: *mut window, pane: *mut window_pane) -> *mut window_pane {
    window_list_neighbor(window, &(*window).last_panes, pane, true)
}

/// Current and saved layouts share one window-owned arena.
#[derive(Default)]
pub struct LayoutTree {
    pub(crate) nodes: GenerationalSlots<LayoutNodeKey, LayoutNode>,
    pub(crate) model: Option<ModelHandle>,
}

pub(crate) struct LayoutNode {
    pub(crate) kind: layout_type,
    pub(crate) floating: bool,
    pub(crate) parent: Option<LayoutNodeKey>,
    pub(crate) children: Vec<LayoutNodeKey>,
    pub(crate) geometry: layout_geometry,
    pub(crate) floating_geometry: layout_geometry,
    pub(crate) pane: Option<PaneKey>,
}

bitflags::bitflags! {
    /// Pane state bits matching the fixed tmux pane flags.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(transparent)]
    pub struct PaneFlags: i32 {
        const REDRAW = 0x1;
        const DROP = 0x2;
        const FOCUSED = 0x4;
        const VISITED = 0x8;
        const ZOOMED = 0x10;
        const NEWSTATUS = 0x20;
        const INPUTOFF = 0x40;
        const CHANGED = 0x80;
        const EXITED = 0x100;
        const STATUSREADY = 0x200;
        const STATUSDRAWN = 0x400;
        const EMPTY = 0x800;
        const STYLECHANGED = 0x1000;
        const THEMECHANGED = 0x2000;
        const UNSEENCHANGES = 0x4000;
        const REDRAWSCROLLBAR = 0x8000;
        const DESTROYED = 0x10000;
        const CMDRUNNING = 0x20000;
        const ACTIVITY = 0x40000;
        const CLOSEONCLICK = 0x80000;
        const CAPTUREALLKEYS = 0x100000;
        const FLOATOVERZOOM = 0x200000;
        const CLOSEONCANCEL = 0x400000;
    }
}

#[repr(C)]
pub struct window_pane {
    pub id: PaneId,
    pub(crate) model: Option<ModelHandle>,
    pub(crate) key: Option<PaneKey>,
    pending_lifecycle: Option<crate::platform::opaque::OpaqueBox<PanePendingLifecycle>>,
    pub references: i32,
    pub active_point: u32,
    pub(crate) window: Option<WindowKey>,
    pub options: *mut OptionStore,
    pub layout_cell: Option<LayoutNodeKey>,
    pub saved_layout_cell: Option<LayoutNodeKey>,
    pub sx: u32,
    pub sy: u32,
    pub xoff: i32,
    pub yoff: i32,
    pub flags: PaneFlags,
    pub sync_dirty: Vec<bool>,
    pub sb_slider_y: u32,
    pub sb_slider_h: u32,
    pub sb_auto_visible: i32,
    pub sb_auto_hover: i32,
    pub(crate) scrollbar_deadline_order: Option<DeadlineDispatchOrder>,
    pub argv: Vec<CString>,
    pub shell: Option<CString>,
    pub cwd: Option<CString>,
    pub pid: i32,
    pub tty: CString,
    pub status: i32,
    pub dead_time: Option<i64>,
    pub wait_item: *mut cmdq_item,
    pub editor: *mut spawn_editor_state,
    pub output_generation: u64,
    pub last_output_time: i64,
    pub last_prompt_time: i64,
    pub cmd_start_time: i64,
    pub cmd_end_time: i64,
    pub cmd_status: i32,
    pub endpoint: EndpointHandle,
    pub offset: window_pane_offset,
    pub base_offset: usize,
    pub resize_queue: window_pane_resizes,
    pub(crate) resize_deadline_order: Option<DeadlineDispatchOrder>,
    pub(crate) sync_deadline_order: Option<DeadlineDispatchOrder>,
    pub ictx: Option<Box<InputParser>>,
    pub cached_gc: Cell,
    pub cached_active_gc: Cell,
    pub cached_dim: u32,
    pub cached_active_dim: u32,
    pub palette: ColourPalette,
    pub last_theme: client_theme,
    pub border_status_line: style_line_entry,
    pub pipe_pid: Option<nix::unistd::Pid>,
    pub pipe_endpoint: EndpointHandle,
    pub pipe_offset: window_pane_offset,
    pub screen: *mut Screen,
    pub base: Screen,
    pub status_screen: Screen,
    pub modes: Vec<*mut window_mode_entry>,
    pub searchstr: Option<CString>,
    pub searchregex: i32,
    pub prompt: Option<Box<prompt>>,
    pub prompt_data: Option<Box<window_pane_prompt>>,
    pub prompt_cx: u32,
    pub border_gc_set: i32,
    pub border_gc: Cell,
    pub active_border_gc_set: i32,
    pub active_border_gc: Cell,
    /// Colours a control client reported for this pane (`refresh-client -r`).
    pub control_bg: Option<Colour>,
    pub control_fg: Option<Colour>,
    pub scrollbar_style: Style,
    pub r: visible_ranges,
}

impl window_pane {
    #[inline]
    pub(crate) fn layout_cell(&self) -> Option<LayoutNodeKey> {
        self.layout_cell
    }

    #[inline]
    pub(crate) fn set_layout_cell(&mut self, cell: Option<LayoutNodeKey>) {
        self.layout_cell = cell;
    }

    #[inline]
    pub(crate) fn saved_layout_cell(&self) -> Option<LayoutNodeKey> {
        self.saved_layout_cell
    }

    #[inline]
    pub(crate) fn set_saved_layout_cell(&mut self, cell: Option<LayoutNodeKey>) {
        self.saved_layout_cell = cell;
    }

    /// Resolve the pane's parent through its retained window storage.
    #[inline]
    pub fn window(&self) -> *mut window {
        let Some(key) = self.window else {
            return ptr::null_mut();
        };
        let model = self
            .model
            .expect("pane with a parent must have a model owner");
        // SAFETY: a registered pane's handle names the live core; the lookup neither re-enters the
        // registry nor keeps a reference past the closure.
        unsafe {
            model.with_registry(|registry| {
                registry
                    .window_storage(key)
                    .map_or(ptr::null_mut(), |window| (window as *const window).cast_mut())
            })
        }
    }

    /// Updates the pane's parent window during creation or movement.
    #[inline]
    pub fn set_window(&mut self, window: &window) {
        self.window = Some(
            window
                .key
                .expect("parent window must be registered"),
        );
    }

    /// Internal identity of a registered pane, distinct from its public pane number.
    #[inline]
    pub(crate) fn model_key(&self) -> PaneKey {
        self.key
            .expect("registered pane must have a key")
    }

    /// The first mode is the active mode; entries keep stable addresses during dispatch.
    #[inline]
    pub fn current_mode(&self) -> *mut window_mode_entry {
        self.modes
            .first()
            .copied()
            .unwrap_or(ptr::null_mut())
    }

    /// Borrows the pane-owned prompt for the existing drawing and key APIs.
    #[inline]
    pub fn prompt_ptr(&mut self) -> *mut prompt {
        self.prompt
            .as_deref_mut()
            .map_or(ptr::null_mut(), |prompt| prompt)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneLifecycleResult {
    Ready,
    Pending,
    Busy,
}

enum PaneCloseAction {
    ServerDestroy {
        notify: bool,
    },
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
            pane: (*wp)
                .endpoint
                .get(),
            pipe: (*wp)
                .pipe_endpoint
                .get(),
            started: false,
            failure_reported: false,
        }
    }

    unsafe fn pipe_from_owner(wp: *mut window_pane) -> Self {
        Self {
            pane: ptr::null_mut(),
            pipe: (*wp)
                .pipe_endpoint
                .get(),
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
            Self::ServerDestroy {
                ..
            }
            | Self::FinalFree
            | Self::Respawn(_) => PaneCloseSet::from_owner(wp),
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
            .flat_map(|owner| {
                owner
                    .close
                    .pointers()
            })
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
    (*w).pending_lifecycle = ptr::null_mut();
    if !pending.is_null() {
        drop(Box::from_raw(pending.cast::<WindowPendingLifecycle>()));
        window_remove_ref(w, b"window lifecycle\0".as_ptr() as *const ::core::ffi::c_char);
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane_prompt {
    pub wp_id: u32,
    pub c: *mut client,
    pub r#type: prompt_type,
}
pub struct window_mode_entry {
    pub wp: *mut window_pane,
    pub(crate) instance: Option<crate::runtime::deadline::ModeInstance>,
    pub swp: *mut window_pane,
    pub mode: &'static WindowModeDescriptor,
    pub state: Option<Box<dyn WindowMode>>,
    removed: bool,
    dispatch_depth: usize,
    pub screen: *mut Screen,
    pub prefix: u32,
    pub kill: i32,
}
/// Immutable metadata and initializer; its address identifies a mode across panes.
pub struct WindowModeDescriptor {
    pub name: &'static CStr,
    pub default_format: Option<&'static CStr>,
    pub flags: i32,
    pub init: unsafe fn(
        *mut window_mode_entry,
        *mut cmdq_item,
        *const cmd_find_state,
        *mut Args,
    ) -> (Box<dyn WindowMode>, *mut Screen),
}

impl WindowModeDescriptor {
    /// Creates metadata for a mode whose initializer directly owns its Rust state.
    pub const fn native(
        name: &'static CStr,
        default_format: Option<&'static CStr>,
        flags: i32,
        init: unsafe fn(
            *mut window_mode_entry,
            *mut cmdq_item,
            *const cmd_find_state,
            *mut Args,
        ) -> (Box<dyn WindowMode>, *mut Screen),
    ) -> Self {
        Self {
            name,
            default_format,
            flags,
            init,
        }
    }

    /// Exposes the default format to C-shaped format consumers during the transition.
    pub fn default_format_ptr(&self) -> *const ::core::ffi::c_char {
        self.default_format
            .expect("mode default format")
            .as_ptr()
    }
}

/// Per-entry behavior; `free` runs at reset, while storage can outlive an active callback.
pub trait WindowMode {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
    unsafe fn free(&mut self, _entry: *mut window_mode_entry);
    unsafe fn resize(&mut self, _entry: *mut window_mode_entry, _sx: u32, _sy: u32) {}
    unsafe fn update(&mut self, _entry: *mut window_mode_entry) {}
    unsafe fn style_changed(&mut self, _entry: *mut window_mode_entry) {}
    unsafe fn key(
        &mut self,
        _entry: *mut window_mode_entry,
        _client: *mut client,
        _session: *mut session,
        _winlink: *mut winlink,
        _key: Key,
        _mouse: *mut MouseEvent,
    ) {
    }
    unsafe fn key_table(&mut self, _entry: *mut window_mode_entry) -> Option<&'static CStr> {
        None
    }
    unsafe fn command(
        &mut self,
        _entry: *mut window_mode_entry,
        _client: *mut client,
        _session: *mut session,
        _winlink: *mut winlink,
        _args: *mut Args,
        _mouse: *mut MouseEvent,
    ) {
    }
    fn supports_command(&self) -> bool {
        false
    }
    unsafe fn formats(&mut self, _entry: *mut window_mode_entry, _tree: *mut format_tree) {}
    unsafe fn screen(&mut self, _entry: *mut window_mode_entry) -> Option<*mut Screen> {
        None
    }
}

/// Retrieves owned state from an entry outside its mode callback; callbacks use `self` instead.
pub unsafe fn window_mode_state<T: WindowMode + 'static>(entry: *mut window_mode_entry) -> *mut T {
    let state = (*entry)
        .state
        .as_mut()
        .expect("mode state is absent");
    state
        .as_any_mut()
        .downcast_mut::<T>()
        .expect("wrong mode state") as *mut T
}

/// Keeps state in place for C-style reentrant callbacks; an active entry is only freed on return.
pub unsafe fn window_mode_call<T>(
    entry: *mut window_mode_entry,
    callback: impl FnOnce(&mut dyn WindowMode) -> T,
) -> T {
    let state = (*entry)
        .state
        .as_deref_mut()
        .expect("mode state is absent") as *mut dyn WindowMode;
    (*entry).dispatch_depth += 1;
    // Reentrant mode callbacks must reach the same allocation, not a second wrapper or state copy.
    let result = callback(&mut *state);
    (*entry).dispatch_depth -= 1;
    if (*entry).removed && (*entry).dispatch_depth == 0 {
        drop(Box::from_raw(entry));
    }
    result
}

unsafe fn new_mode_entry(
    pane: *mut window_pane,
    source_pane: *mut window_pane,
    descriptor: &'static WindowModeDescriptor,
) -> *mut window_mode_entry {
    Box::into_raw(Box::new(window_mode_entry {
        wp: pane,
        instance: None,
        swp: source_pane,
        mode: descriptor,
        state: None,
        removed: false,
        dispatch_depth: 0,
        screen: ptr::null_mut(),
        prefix: 1,
        kill: 0,
    }))
}

unsafe fn release_mode_entry(entry: *mut window_mode_entry) {
    let state = (*entry)
        .state
        .as_deref_mut()
        .expect("mode state is absent") as *mut dyn WindowMode;
    (*entry).removed = true;
    // C runs free before the next mode's resize, even if this entry's key is active.
    (*state).free(entry);
    if (*entry).dispatch_depth == 0 {
        drop(Box::from_raw(entry));
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct window_pane_offset {
    pub used: usize,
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
    pub sx: u32,
    pub sy: u32,
    pub osx: u32,
    pub osy: u32,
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
    pub sx: u32,
    pub sy: u32,
    pub xoff: i32,
    pub yoff: i32,
}
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct layout_type(pub u32);
impl layout_type {
    pub const LAYOUT_LEFTRIGHT: Self = Self(0);
    pub const LAYOUT_TOPBOTTOM: Self = Self(1);
    pub const LAYOUT_WINDOWPANE: Self = Self(2);
}
/// Most recently visited link is at the front.
pub type winlink_stack = Vec<WinLinkKey>;
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct pane_lines(pub u32);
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
pub struct window_pane_input_data {
    pub item: *mut cmdq_item,
    pub wp: u32,
    pub file: Option<ClientFileKey>,
}
pub use crate::platform::libc_bindings::NULL;
pub const DEFAULT_XPIXEL: i32 = 16;
pub const DEFAULT_YPIXEL: i32 = 32;
pub const WINDOW_PANE_NO_MODE: i32 = 0;
pub const WINDOW_PANE_COPY_MODE: i32 = 1;
pub const WINDOW_PANE_VIEW_MODE: i32 = 2;
pub const WINDOW_MODE_HIDE_PANE_STATUS: i32 = 0x1;
pub const WINDOW_MODE_NO_STACK: i32 = 0x2;
pub const WINDOW_MODE_HIDE_SCROLLBARS: i32 = 0x8;
pub const WINDOW_BELL: i32 = 0x1;
pub const WINDOW_ACTIVITY: i32 = 0x2;
pub const WINDOW_SILENCE: i32 = 0x4;
pub const WINDOW_ZOOMED: i32 = 0x8;
pub const WINDOW_WASZOOMED: i32 = 0x10;
pub const WINDOW_ALERTFLAGS: i32 = WINDOW_BELL | WINDOW_ACTIVITY | WINDOW_SILENCE;
pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const WINLINK_VISITED: i32 = 0x8;
pub const PANE_STATUS_OFF: i32 = 0;
pub const PANE_STATUS_TOP: i32 = 1;
pub const PANE_STATUS_BOTTOM: i32 = 2;
pub const PANE_STATUS_TOP_FLOATING: i32 = 3;
pub const PANE_STATUS_BOTTOM_FLOATING: i32 = 4;
pub const PANE_SCROLLBARS_MODAL: i32 = 1;
pub const PANE_SCROLLBARS_ALWAYS: i32 = 2;
pub const PANE_SCROLLBARS_AUTOHIDE: i32 = 3;
pub const PANE_SCROLLBARS_LEFT: i32 = 1;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1;
pub const MOUSE_MASK_BUTTONS: i32 = 195;
pub const MOUSE_MASK_DRAG: i32 = 32;
pub const MOUSE_BUTTON_1: i32 = 0;
pub const CLIENT_EXIT: i32 = 0x4;
pub const CLIENT_SUSPENDED: i32 = 0x40;
pub const CLIENT_EXITED: i32 = 0x100;
pub const CLIENT_DEAD: i32 = 0x200;
pub const CLIENT_CONTROL: i32 = 0x2000;
pub const CLIENT_FOCUSED: i32 = 0x8000;
pub const CLIENT_UNATTACHEDFLAGS: i32 = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const SPAWN_BEFORE: i32 = 0x8;
pub const SPAWN_FULLSIZE: i32 = 0x20;
pub const SPAWN_FLOATING: i32 = 0x100;
static mut WINDOWS: BTreeMap<WindowId, *mut window> = BTreeMap::new();
static mut ALL_WINDOW_PANES: BTreeMap<PaneId, *mut window_pane> = BTreeMap::new();
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlinks_empty(head: *mut winlinks) -> i32 {
    (*head).is_empty() as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlinks_move(dst: *mut winlinks, src: *mut winlinks) {
    *dst = std::mem::take(&mut *src);
}

/// Resolve a link without extending a registry borrow across callbacks.
pub(crate) unsafe fn winlink_pointer(model: ModelHandle, key: WinLinkKey) -> *mut winlink {
    model.with_registry(|registry| {
        registry
            .winlink(key)
            .map_or(ptr::null_mut(), |link| link as *const winlink as *mut winlink)
    })
}

// Ordinary link maps are embedded in sessions. Detached maps in group/renumber
// operations use the explicit-model traversal variants below instead.
unsafe fn winlinks_session(head: *mut winlinks) -> *mut session {
    head.cast::<u8>()
        .sub(mem::offset_of!(session, windows))
        .cast::<session>()
}

unsafe fn winlinks_model(head: *mut winlinks) -> ModelHandle {
    (*winlinks_session(head))
        .model
        .expect("registered session must have a model")
}

pub(crate) unsafe fn winlinks_first_in(head: *mut winlinks, model: ModelHandle) -> *mut winlink {
    (*head)
        .values()
        .next()
        .map_or(ptr::null_mut(), |&key| winlink_pointer(model, key))
}

pub(crate) unsafe fn winlinks_next_in(head: *mut winlinks, link: *mut winlink) -> *mut winlink {
    let model = (*link).model;
    (*head)
        .range((Bound::Excluded((*link).idx), Bound::Unbounded))
        .next()
        .map_or(ptr::null_mut(), |(_, &key)| winlink_pointer(model, key))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn windows_clear() {
    (*(&raw mut WINDOWS)).clear();
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn all_window_panes_clear() {
    (*(&raw mut ALL_WINDOW_PANES)).clear();
}

static mut next_window_pane_id: u32 = 0;
static mut next_window_id: u32 = 0;
static mut next_active_point: u32 = 0;
pub unsafe extern "C" fn windows_remove(mut elm: *mut window) -> *mut window {
    let _ = (*(&raw mut WINDOWS)).remove(&(*elm).id);
    return elm;
}
pub unsafe extern "C" fn windows_first() -> *mut window {
    let ptr = (*(&raw mut WINDOWS))
        .values()
        .next();
    return ptr
        .copied()
        .unwrap_or(ptr::null_mut());
}
pub unsafe extern "C" fn windows_next(mut elm: *mut window) -> *mut window {
    return (*(&raw mut WINDOWS))
        .range((Bound::Excluded((*elm).id), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(ptr::null_mut());
}
pub unsafe extern "C" fn windows_find(mut elm: *mut window) -> *mut window {
    return (*(&raw mut WINDOWS))
        .get(&(*elm).id)
        .copied()
        .unwrap_or(ptr::null_mut());
}
pub unsafe extern "C" fn windows_insert(mut elm: *mut window) -> *mut window {
    match (*(&raw mut WINDOWS)).entry((*elm).id) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    return ptr::null_mut();
}
pub unsafe extern "C" fn winlinks_next(elm: *mut winlink) -> *mut winlink {
    let winlink = &*elm;
    let session = &mut *winlink.session();
    winlinks_next_in(&raw mut session.windows, elm)
}
pub unsafe extern "C" fn winlinks_prev(elm: *mut winlink) -> *mut winlink {
    let winlink = &*elm;
    let session = &mut *winlink.session();
    let head = &raw mut session.windows;
    return (*head)
        .range(..winlink.idx)
        .next_back()
        .map_or(ptr::null_mut(), |(_, &key)| winlink_pointer(winlink.model, key));
}
pub unsafe extern "C" fn winlinks_first(mut head: *mut winlinks) -> *mut winlink {
    if (*head).is_empty() {
        return ptr::null_mut();
    }
    winlinks_first_in(head, winlinks_model(head))
}
pub unsafe extern "C" fn winlinks_last(mut head: *mut winlinks) -> *mut winlink {
    if (*head).is_empty() {
        return ptr::null_mut();
    }
    let model = winlinks_model(head);
    (*head)
        .values()
        .next_back()
        .map_or(ptr::null_mut(), |&key| winlink_pointer(model, key))
}
pub unsafe extern "C" fn winlinks_remove(mut head: *mut winlinks, mut elm: *mut winlink) -> *mut winlink {
    (*head).remove(&(*elm).idx);
    return elm;
}
pub unsafe extern "C" fn winlinks_find(mut head: *mut winlinks, mut elm: *mut winlink) -> *mut winlink {
    return (*head)
        .get(&(*elm).idx)
        .map_or(ptr::null_mut(), |&key| winlink_pointer((*elm).model, key));
}
pub unsafe extern "C" fn winlinks_insert(mut head: *mut winlinks, mut elm: *mut winlink) -> *mut winlink {
    match (*head).entry((*elm).idx) {
        std::collections::btree_map::Entry::Occupied(occupied) => {
            return winlink_pointer((*elm).model, *occupied.get());
        }
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(
                (*elm)
                    .key
                    .expect("registered winlink must have a key"),
            );
        }
    }
    return ptr::null_mut();
}
pub unsafe extern "C" fn window_pane_tree_remove(mut elm: *mut window_pane) -> *mut window_pane {
    let _ = (*(&raw mut ALL_WINDOW_PANES)).remove(&(*elm).id);
    return elm;
}
pub unsafe extern "C" fn window_pane_tree_insert(mut elm: *mut window_pane) -> *mut window_pane {
    match (*(&raw mut ALL_WINDOW_PANES)).entry((*elm).id) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    return ptr::null_mut();
}
pub unsafe extern "C" fn window_pane_tree_find(mut elm: *mut window_pane) -> *mut window_pane {
    return (*(&raw mut ALL_WINDOW_PANES))
        .get(&(*elm).id)
        .copied()
        .unwrap_or(ptr::null_mut());
}
pub unsafe extern "C" fn window_pane_tree_first() -> *mut window_pane {
    let ptr = (*(&raw mut ALL_WINDOW_PANES))
        .values()
        .next();
    return ptr
        .copied()
        .unwrap_or(ptr::null_mut());
}
pub unsafe extern "C" fn window_pane_tree_next(mut elm: *mut window_pane) -> *mut window_pane {
    return (*(&raw mut ALL_WINDOW_PANES))
        .range((Bound::Excluded((*elm).id), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(ptr::null_mut());
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_cmp(mut w1: *mut window, mut w2: *mut window) -> i32 {
    // Window ids are a wrapping u32 sequence in the C model.
    return (*w1)
        .id
        .get()
        .wrapping_sub(
            (*w2)
                .id
                .get(),
        ) as i32;
}
unsafe extern "C" fn window_fire_renamed(mut w: *mut window, mut old_name: *const ::core::ffi::c_char) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    ep = event_payload_create();
    cmd_find_from_window(&mut target, w, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, w);
    event_payload_set_string(ep, c"old_name".as_ptr(), |value| value.c_str(old_name));
    event_payload_set_string(ep, c"new_name".as_ptr(), |value| value.c_str((*w).name));
    events_fire(b"window-renamed\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
unsafe extern "C" fn window_fire_pane_changed(
    mut w: *mut window,
    mut wp: *mut window_pane,
    mut lastwp: *mut window_pane,
) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    ep = event_payload_create();
    cmd_find_from_pane(&mut target, wp, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, w);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    event_payload_set_pane(ep, b"new_pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    if !lastwp.is_null() {
        event_payload_set_pane(ep, b"old_pane\0".as_ptr() as *const ::core::ffi::c_char, lastwp);
    }
    events_fire(b"window-pane-changed\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_fire_pane_moved(
    mut wp: *mut window_pane,
    mut old_w: *mut window,
    mut old_idx: i32,
    mut new_w: *mut window,
    mut new_idx: i32,
) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    ep = event_payload_create();
    cmd_find_from_pane(&mut target, wp, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, new_w);
    event_payload_set_window(ep, b"old_window\0".as_ptr() as *const ::core::ffi::c_char, old_w);
    event_payload_set_window(ep, b"new_window\0".as_ptr() as *const ::core::ffi::c_char, new_w);
    if old_idx != -1 as i32 {
        event_payload_set_int(ep, b"old_window_index\0".as_ptr() as *const ::core::ffi::c_char, old_idx);
    }
    if new_idx != -1 as i32 {
        event_payload_set_int(ep, b"window_index\0".as_ptr() as *const ::core::ffi::c_char, new_idx);
        event_payload_set_int(ep, b"new_window_index\0".as_ptr() as *const ::core::ffi::c_char, new_idx);
    }
    events_fire(b"pane-moved\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
unsafe extern "C" fn window_fire_pane_mode_changed(
    mut name: *const ::core::ffi::c_char,
    mut wp: *mut window_pane,
    mut previous: *const ::core::ffi::c_char,
    mut current: *const ::core::ffi::c_char,
    mut entered: i32,
) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    ep = event_payload_create();
    cmd_find_from_pane(&mut target, wp, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    let pane = &*wp;
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, pane.window());
    if !current.is_null() {
        event_payload_set_string(ep, c"current_mode".as_ptr(), |value| value.c_str(current));
    }
    if !previous.is_null() {
        event_payload_set_string(ep, c"previous_mode".as_ptr(), |value| value.c_str(previous));
    }
    event_payload_set_int(ep, b"mode_entered\0".as_ptr() as *const ::core::ffi::c_char, entered);
    events_fire(name, ep);
}
unsafe extern "C" fn window_fire_pane_prompt(
    mut name: *const ::core::ffi::c_char,
    mut wp: *mut window_pane,
    mut r#type: prompt_type,
) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    let mut type_string: *const ::core::ffi::c_char = prompt_type_string(r#type);
    ep = event_payload_create();
    cmd_find_from_pane(&mut target, wp, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    let pane = &*wp;
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, pane.window());
    event_payload_set_string(ep, c"prompt_type".as_ptr(), |value| value.c_str(type_string));
    events_fire(name, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_cmp(mut wl1: *mut winlink, mut wl2: *mut winlink) -> i32 {
    return (*wl1).idx - (*wl2).idx;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_cmp(mut wp1: *mut window_pane, mut wp2: *mut window_pane) -> i32 {
    // Pane ids are a wrapping u32 sequence in the C model.
    return (*wp1)
        .id
        .get()
        .wrapping_sub(
            (*wp2)
                .id
                .get(),
        ) as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_find_by_window(mut wwl: *mut winlinks, mut w: *mut window) -> *mut winlink {
    let mut wl: *mut winlink = ptr::null_mut();
    wl = winlinks_first(wwl);
    while !wl.is_null() {
        let winlink = &*wl;
        if winlink.window() == w {
            return wl;
        }
        wl = winlinks_next(wl);
    }
    return ptr::null_mut();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_find_by_index(mut wwl: *mut winlinks, mut idx: i32) -> *mut winlink {
    if idx < 0 as i32 {
        fatalx(b"bad index\0".as_ptr() as *const ::core::ffi::c_char);
    }
    (*wwl)
        .get(&idx)
        .map_or(ptr::null_mut(), |&key| winlink_pointer(winlinks_model(wwl), key))
}
pub unsafe fn winlink_find_by_window_id(mut wwl: *mut winlinks, id: WindowId) -> *mut winlink {
    let mut wl: *mut winlink = ptr::null_mut();
    wl = winlinks_first(wwl);
    while !wl.is_null() {
        let winlink = &*wl;
        let window = &*winlink.window();
        if window.id == id {
            return wl;
        }
        wl = winlinks_next(wl);
    }
    return ptr::null_mut();
}
unsafe extern "C" fn winlink_next_index(mut wwl: *mut winlinks, mut idx: i32) -> i32 {
    let mut i: i32 = 0;
    i = idx;
    loop {
        if winlink_find_by_index(wwl, i).is_null() {
            return i;
        }
        if i == INT_MAX {
            i = 0 as i32;
        } else {
            i += 1;
        }
        if i == idx {
            break;
        }
    }
    return -1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_count(mut wwl: *mut winlinks) -> u32 {
    let mut wl: *mut winlink = ptr::null_mut();
    let mut n: u32 = 0;
    n = 0 as u32;
    wl = winlinks_first(wwl);
    while !wl.is_null() {
        n += 1;
        wl = winlinks_next(wl);
    }
    return n;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_add(mut wwl: *mut winlinks, mut idx: i32) -> *mut winlink {
    let mut wl: *mut winlink = ptr::null_mut();
    if idx < 0 as i32 {
        idx = winlink_next_index(wwl, -idx - 1 as i32);
        if idx == -1 as i32 {
            return ptr::null_mut();
        }
    } else if !winlink_find_by_index(wwl, idx).is_null() {
        return ptr::null_mut();
    }
    let session = winlinks_session(wwl);
    let model = (*session)
        .model
        .expect("registered session must have a model");
    let mut link = Box::new(winlink {
        idx,
        model,
        key: None,
        session: (*session)
            .key
            .expect("registered session must have a key"),
        window_key: None,
        flags: 0,
    });
    let key = model
        .with_registry(|registry| registry.try_insert_winlink(link))
        .unwrap_or_else(|_| {
            fatalx(
                b"failed to register winlink\0"
                    .as_ptr()
                    .cast(),
            )
        });
    wl = winlink_pointer(model, key);
    (*wl).key = Some(key);
    winlinks_insert(wwl, wl);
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
            .is_some_and(|registered| ptr::eq(registered as *const window, w.cast_const()))
    });
    if !registered {
        fatalx(b"window is not registered with its model owner\0".as_ptr() as *const ::core::ffi::c_char);
    }
    model
}

unsafe fn winlink_current_window_key(wl: *mut winlink) -> WindowKey {
    let winlink = &*wl;
    let w = winlink.window();
    let key = winlink
        .window_key
        .expect("registered winlink must have a window key");
    let _ = window_model_for_key(w, key);
    key
}

unsafe fn window_retain_link(w: *mut window, key: WindowKey) {
    let model = window_model_for_key(w, key);
    let retained = model.with_registry(|registry| {
        registry
            .retain_window_link(key)
            .is_ok()
    });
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
        if registry
            .release_window_link(key)
            .is_err()
        {
            return None;
        }
        registry
            .window_usage(key)
            .and_then(|usage| {
                usage
                    .links
                    .checked_add(usage.pins)
            })
    });
    let Some(remaining) = remaining else {
        fatalx(b"failed to release window link\0".as_ptr() as *const ::core::ffi::c_char);
    };
    log_debug(
        b"%s: @%u %s, now %zu\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_release_link\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
        from,
        remaining,
    );
    if remaining == 0 {
        window_destroy(w);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_set_window(mut wl: *mut winlink, mut w: *mut window) {
    let key = {
        let window = &*w;
        window
            .key
            .expect("registered window must have a key")
    };
    let previous_window = {
        let winlink = &*wl;
        winlink.window()
    };
    if previous_window == w {
        let _ = winlink_current_window_key(wl);
        return;
    }
    if !previous_window.is_null() {
        let old_key = winlink_current_window_key(wl);
        window_winlinks_remove(previous_window, wl);
        window_release_link(
            previous_window,
            old_key,
            b"winlink_set_window\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    let window = &mut *w;
    let winlink = &mut *wl;
    window
        .winlinks
        .push(
            winlink
                .key
                .expect("registered winlink must have a key"),
        );
    winlink.assign_window(window);
    window_retain_link(w, key);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_remove(mut wwl: *mut winlinks, mut wl: *mut winlink) {
    let winlink = &*wl;
    let mut w: *mut window = winlink.window();
    if !w.is_null() {
        let key = winlink_current_window_key(wl);
        window_winlinks_remove(w, wl);
        window_release_link(w, key, b"winlink_remove\0".as_ptr() as *const ::core::ffi::c_char);
    }
    winlinks_remove(wwl, wl);
    let winlink = &*wl;
    let model = winlink.model;
    let key = winlink
        .key
        .expect("registered winlink must have a key");
    model
        .try_defer_free(DeferredFree::WinLink(key))
        .unwrap_or_else(|_| {
            fatalx(
                b"out of memory\0"
                    .as_ptr()
                    .cast(),
            )
        });
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_next(mut wl: *mut winlink) -> *mut winlink {
    return winlinks_next(wl);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_previous(mut wl: *mut winlink) -> *mut winlink {
    return winlinks_prev(wl);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_next_by_number(
    mut wl: *mut winlink,
    mut s: *mut session,
    mut n: i32,
) -> *mut winlink {
    while n > 0 as i32 {
        wl = winlinks_next(wl);
        if wl.is_null() {
            wl = winlinks_first(&raw mut (*s).windows);
        }
        n -= 1;
    }
    return wl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_previous_by_number(
    mut wl: *mut winlink,
    mut s: *mut session,
    mut n: i32,
) -> *mut winlink {
    while n > 0 as i32 {
        wl = winlinks_prev(wl);
        if wl.is_null() {
            wl = winlinks_last(&raw mut (*s).windows);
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
    (*stack).insert(
        0,
        (*wl)
            .key
            .expect("registered winlink must have a key"),
    );
    (*wl).flags |= WINLINK_VISITED;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_stack_remove(mut stack: *mut winlink_stack, mut wl: *mut winlink) {
    if !wl.is_null() && (*wl).flags & WINLINK_VISITED != 0 {
        let index = (*stack)
            .iter()
            .position(|&key| Some(key) == (*wl).key)
            .expect("visited link belongs to stack");
        (*stack).remove(index);
        (*wl).flags &= !WINLINK_VISITED;
    }
}

/// First reverse link in insertion order.
pub unsafe fn window_winlinks_first(w: *mut window) -> *mut winlink {
    (*w).winlinks
        .first()
        .map_or(ptr::null_mut(), |&key| {
            winlink_pointer(
                (*w).model
                    .expect("registered window must have a model"),
                key,
            )
        })
}

/// Next reverse link, looked up after the current loop body.
pub unsafe fn window_winlinks_next(w: *mut window, wl: *mut winlink) -> *mut winlink {
    let Some(index) = (*w)
        .winlinks
        .iter()
        .position(|&key| Some(key) == (*wl).key)
    else {
        return ptr::null_mut();
    };
    (&(*w).winlinks)
        .get(index + 1)
        .map_or(ptr::null_mut(), |&key| {
            winlink_pointer(
                (*w).model
                    .expect("registered window must have a model"),
                key,
            )
        })
}

/// Remove a reverse link without changing its reference count.
pub unsafe fn window_winlinks_remove(w: *mut window, wl: *mut winlink) {
    let index = (*w)
        .winlinks
        .iter()
        .position(|&key| Some(key) == (*wl).key)
        .expect("window owns winlink");
    (*w).winlinks
        .remove(index);
}

/// Swap windows without releasing either link reference.
pub unsafe fn winlink_swap_windows(first: *mut winlink, second: *mut winlink) {
    let first_winlink = &*first;
    let second_winlink = &*second;
    let first_window_pointer = first_winlink.window();
    let second_window_pointer = second_winlink.window();
    window_winlinks_remove(first_window_pointer, first);
    window_winlinks_remove(second_window_pointer, second);
    let first_winlink = &mut *first;
    let second_window = &mut *second_window_pointer;
    first_winlink.assign_window(second_window);
    second_window
        .winlinks
        .push(
            first_winlink
                .key
                .expect("registered winlink must have a key"),
        );
    let second_winlink = &mut *second;
    let first_window = &mut *first_window_pointer;
    second_winlink.assign_window(first_window);
    first_window
        .winlinks
        .push(
            second_winlink
                .key
                .expect("registered winlink must have a key"),
        );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_find_by_id_str(mut s: *const ::core::ffi::c_char) -> *mut window {
    let mut errstr: *const ::core::ffi::c_char = ptr::null();
    let mut id = WindowId::new(0);
    if *s as i32 != '@' as i32 {
        return ptr::null_mut();
    }
    id = WindowId::new(strtonum(s.offset(1 as i32 as isize), 0 as i64, UINT_MAX as i64, &raw mut errstr) as u32);
    if !errstr.is_null() {
        return ptr::null_mut();
    }
    return window_find_by_id(id);
}
pub(crate) fn window_empty() -> window {
    window {
        id: WindowId::new(0),
        model: None,
        key: None,
        destroyed: false,
        pending_lifecycle: ptr::null_mut(),
        latest: ptr::null_mut(),
        name: ptr::null_mut(),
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
        active: None,
        modal: None,
        modal_last: None,
        was_zoomed: None,
        last_panes: Vec::new(),
        z_order: Vec::new(),
        panes: Vec::new(),
        lastlayout: 0,
        layout: LayoutTree::default(),
        layout_root: None,
        saved_layout_root: None,
        old_layout: ptr::null_mut(),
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
        menu: ptr::null_mut(),
        menu_last_px: 0,
        menu_last_py: 0,
        last_new_pane_x: 0,
        last_new_pane_y: 0,
        sb: 0,
        sb_pos: 0,
        inside_cell: Cell::ZEROED,
        outside_cell: Cell::ZEROED,
        flags: 0,
        alerts_queued: 0,
        alerts_entry: C2Rust_Unnamed_22 {
            tqe_next: ptr::null_mut(),
            tqe_prev: ptr::null_mut(),
        },
        options: ptr::null_mut(),
        winlinks: Vec::new(),
    }
}

pub unsafe fn window_find_by_id(id: WindowId) -> *mut window {
    let mut w = window_empty();
    w.id = id;
    return windows_find(&raw mut w);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_update_activity(mut w: *mut window) {
    gettimeofday(&raw mut (*w).activity_time, NULL);
    alerts_queue(w, WINDOW_ACTIVITY);
}
pub unsafe fn window_create(
    model: ModelHandle,
    mut sx: u32,
    mut sy: u32,
    mut xpixel: u32,
    mut ypixel: u32,
) -> *mut window {
    if xpixel == 0 as u32 {
        xpixel = DEFAULT_XPIXEL as u32;
    }
    if ypixel == 0 as u32 {
        ypixel = DEFAULT_YPIXEL as u32;
    }
    let mut root = Box::new(window_empty());
    let w = Box::as_mut(&mut root) as *mut window;
    (*w).model = Some(model);
    (*w).layout
        .model = Some(model);
    (*w).pending_lifecycle = ptr::null_mut();
    let c2rust_fresh0 = next_window_id;
    // Wraps like C: window ids are a `u32` counter.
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
    (*w).flags = 0 as i32;
    {
        let window = &mut *w;
        window.set_active(None);
    }
    (*w).lastlayout = -1 as i32;
    (*w).set_layout_root(None);
    (*w).sx = sx;
    (*w).sy = sy;
    (*w).manual_sx = sx;
    (*w).manual_sy = sy;
    (*w).xpixel = xpixel;
    (*w).ypixel = ypixel;
    (*w).options = options_create(Some(OptionParent::GlobalWindow));
    (*w).sb =
        options_get_number((*w).options, b"pane-scrollbars\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    (*w).sb_pos =
        options_get_number((*w).options, b"pane-scrollbars-position\0".as_ptr() as *const ::core::ffi::c_char)
            as i32;
    windows_insert(w);
    if gettimeofday(&raw mut (*w).creation_time, NULL) != 0 as i32 {
        fatal(b"gettimeofday failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
    window_update_activity(w);
    log_debug(
        b"%s: @%u create %ux%u (%ux%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_create\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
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
    let key = (*w)
        .key
        .expect("registered window must have a key");
    if !(*w)
        .pending_lifecycle
        .is_null()
    {
        fatalx(
            b"destroying window with pending lifecycle\0"
                .as_ptr()
                .cast(),
        );
    }
    log_debug(
        b"window @%u destroyed (%d references)\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
        window_reference_count(w),
    );
    window_unzoom(w, 0 as i32);
    windows_remove(w);
    layout_free(&mut *w, false);
    if let Some(saved_root) = (*w).saved_layout_root() {
        let mut detached_panes = Vec::new();
        (*w).layout
            .remove_subtree(saved_root, false, &mut detached_panes);
        (*w).set_saved_layout_root(None);
    }
    free((*w).old_layout as *mut ::core::ffi::c_void);
    menu_destroy(w);
    window_destroy_panes(w);
    model.remove_deadline_owner(DeadlineOwner::Window(key));
    options_free((*w).options);
    free((*w).name as *mut ::core::ffi::c_void);
    (*w).destroyed = true;
    let removed = model.with_registry(|registry| registry.take_destroyed_window_if_orphaned(key));
    match removed {
        Ok(Some(root)) => drop(root),
        Ok(None) => {}
        Err(_) => fatalx(b"failed to remove window root\0".as_ptr() as *const ::core::ffi::c_char),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_pane_keeps_destroyed_window_storage_but_not_identity() {
        let owner = Box::new(crate::app::core::CoreState::new());
        let model = owner.handle();
        let mut root = Box::new(window_empty());
        unsafe {
            root.model = Some(model);
            root.layout
                .model = Some(model);
            let window_ptr = Box::as_mut(&mut root) as *mut window;
            let window_key = model.with_registry(|registry| {
                registry
                    .try_insert_window(root)
                    .unwrap_or_else(|_| panic!("window fixture insertion failed"))
            });
            (*window_ptr).key = Some(window_key);

            let mut pane = Box::new(window_pane::empty());
            pane.model = Some(model);
            pane.set_window(&*window_ptr);
            let pane_ptr = Box::as_mut(&mut pane) as *mut window_pane;
            let pane_key = model.with_registry(|registry| {
                registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("pane fixture insertion failed"))
            });
            (*pane_ptr).key = Some(pane_key);
            let selection =
                |window: &window| [window.active(), window.modal(), window.modal_last(), window.was_zoomed()];

            {
                let window = &mut *window_ptr;
                let pane = &*pane_ptr;
                window.set_active(Some(pane));
                window.set_modal(Some(pane));
                window.set_modal_last(Some(pane));
                window.set_was_zoomed(Some(pane));
                assert_eq!(selection(window), [pane_ptr; 4]);
                window.destroyed = true;
            }
            let retained =
                model.with_registry(|registry| registry.take_destroyed_window_if_orphaned(window_key));
            assert!(matches!(retained, Ok(None)));
            assert!(model.with_registry(|registry| {
                registry
                    .window(window_key)
                    .is_none()
            }));
            let retained = model.with_registry(|registry| {
                registry
                    .window_storage(window_key)
                    .unwrap() as *const window
            });
            assert_eq!(retained, window_ptr.cast_const());
            let pane = &*pane_ptr;
            assert_eq!(pane.window(), window_ptr);
            {
                let window = &mut *window_ptr;
                // Selection resolves independently of pane-list membership during teardown.
                assert_eq!(selection(window), [pane_ptr; 4]);

                window.set_active(None);
                window.set_modal(None);
                window.set_modal_last(None);
                window.set_was_zoomed(None);
                assert_eq!(selection(window), [ptr::null_mut(); 4]);
            }

            let pane = model.with_registry(|registry| {
                registry
                    .remove_pane(pane_key)
                    .unwrap()
            });
            drop(pane);
            let removed = model.with_registry(|registry| registry.take_destroyed_window_if_orphaned(window_key));
            drop(
                removed
                    .expect("window storage removal failed")
                    .expect("window must be orphaned"),
            );
            assert!(model.with_registry(|registry| {
                registry
                    .window_storage(window_key)
                    .is_none()
            }));
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_destroy_ready(mut wp: *mut window_pane) -> i32 {
    let mut n: i32 = 0;
    #[cfg(soma_internal_resource_probe)]
    if window_pane_pipe_fd(wp).is_some() {
        crate::runtime::probe::observe_pipe_queue(
            (*wp)
                .id
                .get(),
            "destroy_ready",
            window_pane_pipe_queue(wp),
        );
    }
    if window_pane_pipe_fd(wp).is_some() && window_pane_pipe_queue(wp) != 0 {
        return 0 as i32;
    }
    if ioctl(window_pane_fd(wp).unwrap_or(-1), FIONREAD as u64, &raw mut n) != -1 as i32 && n > 0 as i32 {
        return 0 as i32;
    }
    if !(*wp)
        .flags
        .contains(PaneFlags::EXITED)
    {
        return 0 as i32;
    }
    if !(*wp)
        .wait_item
        .is_null()
        && !(*wp)
            .flags
            .contains(PaneFlags::STATUSREADY)
    {
        return 0 as i32;
    }
    if !(*wp)
        .editor
        .is_null()
        && !(*wp)
            .flags
            .contains(PaneFlags::STATUSREADY)
    {
        return 0 as i32;
    }
    return 1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_add_ref(mut w: *mut window, mut from: *const ::core::ffi::c_char) {
    let key = (*w)
        .key
        .expect("registered window must have a key");
    let model = window_model_for_key(w, key);
    let pinned = model.with_registry(|registry| {
        registry
            .pin_window(key)
            .is_ok()
    });
    if !pinned {
        fatalx(b"failed to pin window\0".as_ptr() as *const ::core::ffi::c_char);
    }
    let references = window_reference_count(w);
    log_debug(
        b"%s: @%u %s, now %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_add_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
        from,
        references,
    );
}

pub(crate) unsafe fn window_reference_count(w: *mut window) -> u32 {
    let key = (*w)
        .key
        .expect("registered window must have a key");
    let model = window_model_for_key(w, key);
    let references = model.with_registry(|registry| {
        registry
            .window_usage(key)
            .and_then(|usage| {
                usage
                    .links
                    .checked_add(usage.pins)
            })
    });
    let Some(references) = references.and_then(|count| u32::try_from(count).ok()) else {
        fatalx(b"invalid window reference count\0".as_ptr() as *const ::core::ffi::c_char);
    };
    references
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_remove_ref(mut w: *mut window, mut from: *const ::core::ffi::c_char) {
    let key = (*w)
        .key
        .expect("registered window must have a key");
    let model = window_model_for_key(w, key);
    if window_reference_count(w) == 1 as u32 {
        events_fire_window(b"window-closed\0".as_ptr() as *const ::core::ffi::c_char, w);
    }
    let remaining = model.with_registry(|registry| {
        if registry
            .unpin_window(key)
            .is_err()
        {
            return None;
        }
        registry
            .window_usage(key)
            .and_then(|usage| {
                usage
                    .links
                    .checked_add(usage.pins)
            })
    });
    let Some(remaining) = remaining else {
        fatalx(b"failed to unpin window\0".as_ptr() as *const ::core::ffi::c_char);
    };
    log_debug(
        b"%s: @%u %s, now %zu\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_remove_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
        from,
        remaining,
    );
    if remaining == 0 {
        window_destroy(w);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_add_ref(mut wp: *mut window_pane, mut from: *const ::core::ffi::c_char) {
    (*wp).references += 1;
    log_debug(
        b"%s: %%%u %s, now %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pane_add_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp)
            .id
            .get(),
        from,
        (*wp).references,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_remove_ref(mut wp: *mut window_pane, mut from: *const ::core::ffi::c_char) {
    (*wp).references -= 1;
    log_debug(
        b"%s: %%%u %s, now %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pane_remove_ref\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp)
            .id
            .get(),
        from,
        (*wp).references,
    );
    if (*wp).references == 0 as i32 {
        window_pane_free(wp);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_set_name(
    mut w: *mut window,
    mut new_name: *const ::core::ffi::c_char,
    mut untrusted: i32,
) {
    let mut last: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut name: *mut ::core::ffi::c_char = ptr::null_mut();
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
    mut sx: u32,
    mut sy: u32,
    mut xpixel: i32,
    mut ypixel: i32,
) {
    if xpixel == 0 as i32 {
        xpixel = DEFAULT_XPIXEL;
    }
    if ypixel == 0 as i32 {
        ypixel = DEFAULT_YPIXEL;
    }
    log_debug(
        b"%s: @%u resize %ux%u (%ux%u)\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_resize\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
        sx,
        sy,
        if xpixel == -1 as i32 {
            (*w).xpixel
        } else {
            xpixel as u32
        },
        if ypixel == -1 as i32 {
            (*w).ypixel
        } else {
            ypixel as u32
        },
    );
    (*w).sx = sx;
    (*w).sy = sy;
    if !(*w)
        .menu
        .is_null()
    {
        menu_resize((*w).menu, w);
        server_redraw_window(w);
    }
    if xpixel != -1 as i32 {
        (*w).xpixel = xpixel as u32;
    }
    if ypixel != -1 as i32 {
        (*w).ypixel = ypixel as u32;
    }
    redraw_invalidate_scene(w);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_send_resize(mut wp: *mut window_pane, mut sx: u32, mut sy: u32) {
    let pane = &*wp;
    let w: *mut window = pane.window();
    let mut ws: winsize = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let Some(fd) = window_pane_fd(wp) else {
        return;
    };
    log_debug(
        b"%s: %%%u resize to %u,%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pane_send_resize\0".as_ptr() as *const ::core::ffi::c_char,
        pane.id
            .get(),
        sx,
        sy,
    );
    ws.ws_col = sx as u16;
    ws.ws_row = sy as u16;
    // winsize stores only the low 16 bits.
    let window = &*w;
    ws.ws_xpixel = (window.xpixel as u64 * u64::from(ws.ws_col)) as u16;
    ws.ws_ypixel = (window.ypixel as u64 * u64::from(ws.ws_row)) as u16;
    if ioctl(fd, TIOCSWINSZ as u64, &raw mut ws) == -1 as i32 {
        fatal(b"ioctl failed\0".as_ptr() as *const ::core::ffi::c_char);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_has_floating_panes(mut w: *mut window) -> i32 {
    let mut wp = window_pane_first(w);
    while !wp.is_null() {
        if window_pane_is_floating(wp) != 0 {
            return 1 as i32;
        }
        wp = window_pane_next(w, wp);
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_has_pane(mut w: *mut window, mut wp: *mut window_pane) -> i32 {
    let Some(pane) = wp.as_ref() else {
        return 0;
    };
    (*w).panes
        .contains(&pane.model_key()) as i32
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_contains(mut wp: *mut window_pane, mut x: u32, mut y: u32) -> i32 {
    let mut xoff: i32 = 0;
    let mut yoff: i32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if window_pane_is_visible(wp) == 0 {
        return 0 as i32;
    }
    window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
    if window_pane_is_floating(wp) == 0 {
        if (x as i32) < xoff || x > (xoff + sx as i32) as u32 {
            return 0 as i32;
        }
        if (y as i32) < yoff || y > (yoff + sy as i32) as u32 {
            return 0 as i32;
        }
    } else if window_pane_get_pane_lines(wp).0 == pane_lines::PANE_LINES_NONE.0 {
        if (x as i32) < xoff || x as i32 >= xoff + sx as i32 {
            return 0 as i32;
        }
        if (y as i32) < yoff || y as i32 >= yoff + sy as i32 {
            return 0 as i32;
        }
    } else {
        if (x as i32) < xoff - 1 as i32 || x > (xoff + sx as i32) as u32 {
            return 0 as i32;
        }
        if (y as i32) < yoff - 1 as i32 || y > (yoff + sy as i32) as u32 {
            return 0 as i32;
        }
    }
    return 1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_update_focus(mut w: *mut window) {
    if !w.is_null() {
        let window = &*w;
        log_debug(
            b"%s: @%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_update_focus\0".as_ptr() as *const ::core::ffi::c_char,
            window
                .id
                .get(),
        );
        window_pane_update_focus(window.active());
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_update_focus(mut wp: *mut window_pane) {
    let mut c: *mut client = ptr::null_mut();
    let mut focused: i32 = 0 as i32;
    if !wp.is_null() {
        let pane = &*wp;
        if pane
            .flags
            .contains(PaneFlags::EXITED)
        {
            return;
        }
        let window_pointer = pane.window();
        let window = &*window_pointer;
        if wp != window.active() {
            focused = 0 as i32;
        } else {
            c = server_clients.tqh_first;
            while !c.is_null() {
                let client = &*c;
                let session_pointer = client.session;
                let matches_window = if session_pointer.is_null() {
                    false
                } else {
                    let session = &*session_pointer;
                    if session.attached == 0 || client.flags & CLIENT_FOCUSED as u64 == 0 {
                        false
                    } else {
                        let current_winlink = &*session.current();
                        current_winlink.window() == window_pointer
                            && client
                                .overlay_draw
                                .is_none()
                            && window
                                .menu
                                .is_null()
                    }
                };
                if matches_window {
                    focused = 1 as i32;
                    break;
                } else {
                    c = client
                        .entry
                        .tqe_next;
                }
            }
        }
        let was_focused = pane
            .flags
            .contains(PaneFlags::FOCUSED);
        if focused == 0 && was_focused {
            log_debug(
                b"%s: %%%u focus out\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_update_focus\0".as_ptr() as *const ::core::ffi::c_char,
                pane.id
                    .get(),
            );
            if pane
                .base
                .mode
                .contains(ScreenMode::FOCUS_EVENTS)
            {
                window_pane_write(wp, b"\x1B[O");
            }
            events_fire_pane(b"pane-focus-out\0".as_ptr() as *const ::core::ffi::c_char, wp);
            let pane = &mut *wp;
            pane.flags
                .remove(PaneFlags::FOCUSED);
        } else if focused != 0 && !was_focused {
            log_debug(
                b"%s: %%%u focus in\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_update_focus\0".as_ptr() as *const ::core::ffi::c_char,
                pane.id
                    .get(),
            );
            if pane
                .base
                .mode
                .contains(ScreenMode::FOCUS_EVENTS)
            {
                window_pane_write(wp, b"\x1B[I");
            }
            events_fire_pane(b"pane-focus-in\0".as_ptr() as *const ::core::ffi::c_char, wp);
            let pane = &mut *wp;
            pane.flags
                .insert(PaneFlags::FOCUSED);
        } else {
            log_debug(
                b"%s: %%%u focus unchanged\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_update_focus\0".as_ptr() as *const ::core::ffi::c_char,
                pane.id
                    .get(),
            );
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_set_active_pane(
    mut w: *mut window,
    mut wp: *mut window_pane,
    mut notify: i32,
) -> i32 {
    let mut lastwp: *mut window_pane = ptr::null_mut();
    log_debug(
        b"%s: pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_set_active_pane\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp)
            .id
            .get(),
    );
    let window = &mut *w;
    if wp == window.active() {
        return 0 as i32;
    }
    let modal = window.modal();
    if !modal.is_null() && wp != modal {
        return 0 as i32;
    }
    let zoomed = window.flags & WINDOW_ZOOMED != 0;
    if zoomed && window_pane_is_visible(wp) == 0 {
        window_unzoom(w, 1 as i32);
    }
    let window = &mut *w;
    lastwp = window.active();
    window_pane_stack_remove(&raw mut window.last_panes, wp);
    window_pane_stack_push(&raw mut window.last_panes, lastwp);
    window.set_active(wp.as_ref());
    let c2rust_fresh1 = next_active_point;
    // Wraps like C: active-pane order is a `u32` sequence.
    next_active_point = next_active_point.wrapping_add(1);
    let active_pointer = window.active();
    let active_pane = &mut *active_pointer;
    active_pane.active_point = c2rust_fresh1;
    active_pane
        .flags
        .insert(PaneFlags::CHANGED);
    if options_get_number(global_options, b"focus-events\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
        window_pane_update_focus(lastwp);
        window_pane_update_focus(active_pointer);
    }
    tty_update_window_offset(w);
    server_redraw_window(w);
    if notify != 0 {
        window_fire_pane_changed(w, active_pointer, lastwp);
    }
    return 1 as i32;
}
unsafe fn window_pane_get_palette(mut wp: *mut window_pane, mut c: Colour) -> Option<Colour> {
    if wp.is_null() {
        return None;
    }
    (*wp)
        .palette
        .get(c)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_redraw_active_switch(mut w: *mut window, mut wp: *mut window_pane) {
    let mut gc1: *mut Cell = ptr::null_mut();
    let mut gc2: *mut Cell = ptr::null_mut();
    let mut c1: Option<Colour> = None;
    let mut c2: Option<Colour> = None;
    let window = &*w;
    let modal = window.modal();
    if !modal.is_null() && wp != modal {
        return;
    }
    if wp == window.active() {
        return;
    }
    loop {
        gc1 = &raw mut (*wp).cached_gc;
        gc2 = &raw mut (*wp).cached_active_gc;
        if grid_cells_look_equal(gc1, gc2) == 0 {
            (*wp)
                .flags
                .insert(PaneFlags::REDRAW);
        } else if (*wp).cached_dim != (*wp).cached_active_dim {
            (*wp)
                .flags
                .insert(PaneFlags::REDRAW);
        } else {
            c1 = window_pane_get_palette(wp, (*gc1).foreground);
            c2 = window_pane_get_palette(wp, (*gc2).foreground);
            if c1 != c2 {
                (*wp)
                    .flags
                    .insert(PaneFlags::REDRAW);
            } else {
                c1 = window_pane_get_palette(wp, (*gc1).background);
                c2 = window_pane_get_palette(wp, (*gc2).background);
                if c1 != c2 {
                    (*wp)
                        .flags
                        .insert(PaneFlags::REDRAW);
                }
            }
        }
        let active = {
            let window = &*w;
            window.active()
        };
        if wp == active {
            break;
        }
        if window_pane_is_floating(wp) != 0 {
            window_pane_z_move(w, wp, 0);
            (*wp)
                .flags
                .insert(PaneFlags::REDRAW);
            redraw_invalidate_scene(w);
        }
        let window = &*w;
        wp = window.active();
        if wp.is_null() {
            break;
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_get_active_at(mut w: *mut window, mut x: u32, mut y: u32) -> *mut window_pane {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut pane_status: i32 = 0;
    let mut xoff: i32 = 0;
    let mut yoff: i32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    pane_status = window_get_pane_status(w);
    let window = &*w;
    let modal = window.modal();
    if !modal.is_null() {
        if window_pane_contains(modal, x, y) != 0 {
            return modal;
        }
        return ptr::null_mut();
    }
    if pane_status == PANE_STATUS_TOP {
        wp = window_pane_zfirst(w);
        while !wp.is_null() {
            if !(window_pane_is_visible(wp) == 0 || window_pane_is_floating(wp) != 0) {
                window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
                if !((x as i32) < xoff || x > (xoff + sx as i32) as u32) {
                    if y as i32 == yoff - 1 as i32 {
                        return wp;
                    }
                }
            }
            wp = window_pane_znext(w, wp);
        }
    }
    wp = window_pane_zfirst(w);
    while !wp.is_null() {
        's_73: {
            if window_pane_is_visible(wp) != 0 {
                window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
                if window_pane_is_floating(wp) == 0 {
                    if (x as i32) < xoff || x > (xoff + sx as i32) as u32 {
                        break 's_73;
                    } else if pane_status == PANE_STATUS_TOP {
                        if (y as i32) < yoff - 1 as i32 || y > (yoff + sy as i32) as u32 {
                            break 's_73;
                        }
                    } else if (y as i32) < yoff || y > (yoff + sy as i32) as u32 {
                        break 's_73;
                    }
                } else if window_pane_get_pane_lines(wp).0 == pane_lines::PANE_LINES_NONE.0 {
                    if (x as i32) < xoff || x as i32 >= xoff + sx as i32 {
                        break 's_73;
                    } else if (y as i32) < yoff || y as i32 >= yoff + sy as i32 {
                        break 's_73;
                    }
                } else if (x as i32) < xoff - 1 as i32 || x > (xoff + sx as i32) as u32 {
                    break 's_73;
                } else if (y as i32) < yoff - 1 as i32 || y > (yoff + sy as i32) as u32 {
                    break 's_73;
                }
                return wp;
            }
        }
        wp = window_pane_znext(w, wp);
    }
    return ptr::null_mut();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_find_string(
    mut w: *mut window,
    mut s: *const ::core::ffi::c_char,
) -> *mut window_pane {
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut top: u32 = 0 as u32;
    let mut bottom: u32 = (*w).sy - 1;
    let mut status: i32 = 0;
    x = (*w).sx / 2;
    y = (*w).sy / 2;
    status = window_get_pane_status(w);
    if status == PANE_STATUS_TOP {
        top += 1;
    } else if status == PANE_STATUS_BOTTOM {
        // A one-row window with a bottom pane border has no interior row.
        bottom = bottom.wrapping_sub(1);
    }
    if strcasecmp(s, b"top\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        y = top;
    } else if strcasecmp(s, b"bottom\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        y = bottom;
    } else if strcasecmp(s, b"left\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        x = 0 as u32;
    } else if strcasecmp(s, b"right\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        x = (*w).sx - 1;
    } else if strcasecmp(s, b"top-left\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        x = 0 as u32;
        y = top;
    } else if strcasecmp(s, b"top-right\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        x = (*w).sx - 1;
        y = top;
    } else if strcasecmp(s, b"bottom-left\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        x = 0 as u32;
        y = bottom;
    } else if strcasecmp(s, b"bottom-right\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
        x = (*w).sx - 1;
        y = bottom;
    } else {
        return ptr::null_mut();
    }
    return window_get_active_at(w, x, y);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_zoom(mut wp: *mut window_pane) -> i32 {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let mut wp1: *mut window_pane = ptr::null_mut();
    if (*w).flags & WINDOW_ZOOMED != 0 {
        return -1 as i32;
    }
    if window_count_panes(w, 1 as i32) == 1 as u32 {
        return -1 as i32;
    }
    let window = &*w;
    let active_pointer = window.active();
    let active_allows_zoom = if active_pointer.is_null() {
        false
    } else {
        let active_pane = &*active_pointer;
        active_pane
            .flags
            .contains(PaneFlags::FLOATOVERZOOM)
            && window_pane_is_floating(active_pointer) != 0
    };
    if active_pointer != wp && !active_allows_zoom {
        window_set_active_pane(w, wp, 1 as i32);
    }
    (*wp)
        .flags
        .insert(PaneFlags::ZOOMED);
    wp1 = window_pane_first(w);
    while !wp1.is_null() {
        let pane = &mut *wp1;
        pane.set_saved_layout_cell(pane.layout_cell());
        pane.set_layout_cell(None);
        wp1 = window_pane_next(w, wp1);
    }
    let window = &mut *w;
    window.set_saved_layout_root(window.layout_root());
    layout_init(&mut *w, &mut *wp);
    wp1 = window_pane_first(w);
    while !wp1.is_null() {
        let pane = &*wp1;
        if wp1 != wp
            && pane
                .flags
                .contains(PaneFlags::FLOATOVERZOOM)
        {
            if let Some(saved_cell) = pane.saved_layout_cell() {
                if (*w)
                    .layout
                    .is_floating(saved_cell)
                {
                    let geometry = (*w)
                        .layout
                        .geometry(saved_cell);
                    let cell = layout_floating_pane(&mut *w, Some(&*wp), geometry);
                    layout_assign_pane(&mut *w, cell, &mut *wp1, false);
                }
            }
        }
        wp1 = window_pane_next(w, wp1);
    }
    let saved_cell = (*wp)
        .saved_layout_cell()
        .expect("zoomed pane must have a saved cell");
    if (*w)
        .layout
        .is_floating(saved_cell)
    {
        let window = &*w;
        let back = window
            .z_order
            .len()
            - 1;
        window_pane_z_move(w, wp, back);
    }
    (*w).flags |= WINDOW_ZOOMED;
    events_fire_window(b"window-zoomed\0".as_ptr() as *const ::core::ffi::c_char, w);
    events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    redraw_invalidate_scene(w);
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_unzoom(mut w: *mut window, mut notify: i32) -> i32 {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut zoomed: *mut window_pane = ptr::null_mut();
    if !(*w).flags & WINDOW_ZOOMED != 0 {
        return -1 as i32;
    }
    wp = window_pane_first(w);
    while !wp.is_null() {
        if (*wp)
            .flags
            .contains(PaneFlags::ZOOMED)
        {
            zoomed = wp;
        }
        if (*wp)
            .flags
            .contains(PaneFlags::FLOATOVERZOOM)
        {
            if !(*wp)
                .flags
                .contains(PaneFlags::ZOOMED)
            {
                let pane = &*wp;
                if let (Some(saved), Some(current)) = (pane.saved_layout_cell(), pane.layout_cell()) {
                    let geometry = (*w)
                        .layout
                        .geometry(current);
                    let floating_geometry = (*w)
                        .layout
                        .floating_geometry(current);
                    (*w).layout
                        .set_geometry(saved, geometry);
                    (*w).layout
                        .set_floating_geometry(saved, floating_geometry);
                }
            }
        }
        wp = window_pane_next(w, wp);
    }
    (*w).flags &= !WINDOW_ZOOMED;
    layout_free(&mut *w, false);
    let window = &mut *w;
    window.set_layout_root(window.saved_layout_root());
    window.set_saved_layout_root(None);
    wp = window_pane_first(w);
    while !wp.is_null() {
        let pane = &mut *wp;
        pane.set_layout_cell(pane.saved_layout_cell());
        pane.set_saved_layout_cell(None);
        (*wp)
            .flags
            .remove(PaneFlags::ZOOMED);
        wp = window_pane_next(w, wp);
    }
    if !zoomed.is_null() && window_pane_is_floating(zoomed) != 0 {
        let window = &*w;
        if zoomed == window.active() {
            window_pane_z_move(w, zoomed, 0);
        } else {
            window_pane_z_back(w, zoomed);
        }
    }
    layout_fix_panes(&mut *w, None);
    if notify != 0 {
        events_fire_window(b"window-unzoomed\0".as_ptr() as *const ::core::ffi::c_char, w);
        events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    }
    redraw_invalidate_scene(w);
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_zoomed_pane(mut w: *mut window) -> *mut window_pane {
    let mut wp: *mut window_pane = ptr::null_mut();
    if !(*w).flags & WINDOW_ZOOMED != 0 {
        return ptr::null_mut();
    }
    wp = window_pane_zlast(w);
    while !wp.is_null() {
        if (*wp)
            .layout_cell()
            .is_some()
            && window_pane_is_floating(wp) == 0
        {
            return wp;
        }
        wp = window_pane_zprevious(w, wp);
    }
    return ptr::null_mut();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_active_pane_is_over_zoom(mut w: *mut window) -> i32 {
    let window = &*w;
    if !window.flags & WINDOW_ZOOMED != 0 {
        return 0 as i32;
    }
    let active_pointer = window.active();
    if active_pointer.is_null() {
        return 0 as i32;
    }
    let active_pane = &*active_pointer;
    if !active_pane
        .flags
        .contains(PaneFlags::FLOATOVERZOOM)
    {
        return 0 as i32;
    }
    return window_pane_is_floating(active_pointer);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_push_zoom(mut w: *mut window, mut always: i32, mut flag: i32) -> i32 {
    let mut wp: *mut window_pane = window_zoomed_pane(w);
    log_debug(
        b"%s: @%u %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_push_zoom\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
        (flag != 0 && (*w).flags & WINDOW_ZOOMED != 0) as i32,
    );
    if flag != 0 && (always != 0 || (*w).flags & WINDOW_ZOOMED != 0) {
        (*w).flags |= WINDOW_WASZOOMED;
    } else {
        (*w).flags &= !WINDOW_WASZOOMED;
    }
    let window = &mut *w;
    if window.flags & WINDOW_WASZOOMED != 0 {
        window.set_was_zoomed(wp.as_ref());
    } else {
        window.set_was_zoomed(None);
    }
    return (window_unzoom(w, 1 as i32) == 0 as i32) as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pop_zoom(mut w: *mut window) -> i32 {
    let window = &mut *w;
    let mut wp: *mut window_pane = window.was_zoomed();
    log_debug(
        b"%s: @%u %d\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pop_zoom\0".as_ptr() as *const ::core::ffi::c_char,
        window
            .id
            .get(),
        (window.flags & WINDOW_WASZOOMED != 0) as i32,
    );
    if window.flags & WINDOW_WASZOOMED != 0 {
        window.flags &= !WINDOW_WASZOOMED;
        window.set_was_zoomed(None);
        let active_pointer = window.active();
        if !active_pointer.is_null() {
            let active_pane = &*active_pointer;
            if !active_pane
                .flags
                .contains(PaneFlags::FLOATOVERZOOM)
                || window_pane_is_floating(active_pointer) == 0
            {
                wp = active_pointer;
            }
        }
        if wp.is_null() || window_has_pane(w, wp) == 0 {
            let window = &*w;
            wp = window.active();
        }
        if !wp.is_null() {
            return (window_zoom(wp) == 0 as i32) as i32;
        }
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_add_pane(
    mut w: *mut window,
    mut other: *mut window_pane,
    mut hlimit: u32,
    mut flags: i32,
) -> *mut window_pane {
    let mut wp: *mut window_pane = ptr::null_mut();
    if other.is_null() {
        let window = &*w;
        other = window.active();
    }
    wp = window_pane_create(w, (*w).sx, (*w).sy, hlimit);
    let pane_key = (*wp).model_key();
    if (*w)
        .panes
        .is_empty()
    {
        log_debug(
            b"%s: @%u at start\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_add_pane\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id
                .get(),
        );
        (*w).panes
            .push(pane_key);
    } else if flags & SPAWN_BEFORE != 0 {
        log_debug(
            b"%s: @%u before %%%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_add_pane\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id
                .get(),
            (*wp)
                .id
                .get(),
        );
        if flags & SPAWN_FULLSIZE != 0 {
            (*w).panes
                .insert(0, pane_key);
        } else {
            let other_key = (*other).model_key();
            let index = (*w)
                .panes
                .iter()
                .position(|key| *key == other_key)
                .expect("pane not in window");
            (*w).panes
                .insert(index, pane_key);
        }
    } else {
        log_debug(
            b"%s: @%u after %%%u\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_add_pane\0".as_ptr() as *const ::core::ffi::c_char,
            (*w).id
                .get(),
            (*wp)
                .id
                .get(),
        );
        if flags & (SPAWN_FULLSIZE | SPAWN_FLOATING) != 0 {
            (*w).panes
                .push(pane_key);
        } else {
            let other_key = (*other).model_key();
            let index = (*w)
                .panes
                .iter()
                .position(|key| *key == other_key)
                .expect("pane not in window");
            (*w).panes
                .insert(index + 1, pane_key);
        }
    }
    if !flags & SPAWN_FLOATING != 0 {
        (*w).z_order
            .push(pane_key);
    } else {
        let window = &mut *w;
        let modal_pointer = window.modal();
        if !modal_pointer.is_null() {
            let modal_pane = &*modal_pointer;
            let modal_key = modal_pane.model_key();
            let index = window
                .z_order
                .iter()
                .position(|key| *key == modal_key)
                .expect("modal pane not in z order");
            window
                .z_order
                .insert(index + 1, pane_key);
        } else {
            window
                .z_order
                .insert(0, pane_key);
        }
    }
    redraw_invalidate_scene(w);
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_lost_pane(
    mut w: *mut window,
    mut wp: *mut window_pane,
    previous: *mut window_pane,
    next: *mut window_pane,
) {
    let mut lastwp: *mut window_pane = ptr::null_mut();
    log_debug(
        b"%s: @%u pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_lost_pane\0".as_ptr() as *const ::core::ffi::c_char,
        (*w).id
            .get(),
        (*wp)
            .id
            .get(),
    );
    if wp == marked_pane_state().pane() {
        server_clear_marked();
    }
    let (was_active, was_modal) = {
        let window = &mut *w;
        if wp == window.modal_last() {
            window.set_modal_last(None);
        }
        if wp == window.was_zoomed() {
            window.set_was_zoomed(None);
        }
        window_pane_stack_remove(&raw mut window.last_panes, wp);
        (wp == window.active(), wp == window.modal())
    };
    if was_active {
        lastwp = ptr::null_mut();
        if was_modal {
            let window = &mut *w;
            lastwp = window.modal_last();
            window.set_modal(None);
            window.set_modal_last(None);
        }
        if !lastwp.is_null() && window_has_pane(w, lastwp) != 0 {
            let window = &mut *w;
            window.set_active(lastwp.as_ref());
        } else {
            let previous_active = window_pane_last_first(w);
            let window = &mut *w;
            window.set_active(previous_active.as_ref());
        }
        let window = &mut *w;
        if window
            .active()
            .is_null()
        {
            window.set_active(previous.as_ref());
            if window
                .active()
                .is_null()
            {
                window.set_active(next.as_ref());
            }
        }
        let active_pointer = window.active();
        if !active_pointer.is_null() {
            window_pane_stack_remove(&raw mut window.last_panes, active_pointer);
            let active_pane = &mut *active_pointer;
            active_pane
                .flags
                .insert(PaneFlags::CHANGED);
            window_fire_pane_changed(w, active_pointer, wp);
            window_update_focus(w);
        }
    } else if was_modal {
        let window = &mut *w;
        window.set_modal_last(None);
        let modal_last = window.modal_last();
        window.set_modal(modal_last.as_ref());
    }
    redraw_invalidate_scene(w);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_remove_pane(mut w: *mut window, mut wp: *mut window_pane) {
    let previous = window_pane_previous(w, wp);
    let next = window_pane_next(w, wp);
    window_lost_pane(w, wp, previous, next);
    let key = (*wp).model_key();
    (*w).panes
        .retain(|pane| *pane != key);
    (*w).z_order
        .retain(|pane| *pane != key);
    redraw_invalidate_scene(w);
    window_pane_destroy(wp);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_at_index(mut w: *mut window, mut idx: u32) -> *mut window_pane {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut n: u32 = 0;
    n = options_get_number((*w).options, b"pane-base-index\0".as_ptr() as *const ::core::ffi::c_char) as u32;
    wp = window_pane_first(w);
    while !wp.is_null() {
        if n == idx {
            return wp;
        }
        n += 1;
        wp = window_pane_next(w, wp);
    }
    return ptr::null_mut();
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_next_by_number(
    mut w: *mut window,
    mut wp: *mut window_pane,
    mut n: u32,
) -> *mut window_pane {
    while n > 0 as u32 {
        wp = window_pane_next(w, wp);
        if wp.is_null() {
            wp = window_pane_first(w);
        }
        n -= 1;
    }
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_previous_by_number(
    mut w: *mut window,
    mut wp: *mut window_pane,
    mut n: u32,
) -> *mut window_pane {
    while n > 0 as u32 {
        wp = window_pane_previous(w, wp);
        if wp.is_null() {
            wp = window_pane_last(w);
        }
        n -= 1;
    }
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_index(mut wp: *mut window_pane, mut i: *mut u32) -> i32 {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let mut wq: *mut window_pane = ptr::null_mut();
    *i = options_get_number((*w).options, b"pane-base-index\0".as_ptr() as *const ::core::ffi::c_char) as u32;
    wq = window_pane_first(w);
    while !wq.is_null() {
        if wp == wq {
            return 0 as i32;
        }
        *i += 1;
        wq = window_pane_next(w, wq);
    }
    return -1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_zindex(mut wp: *mut window_pane, mut i: *mut u32) -> i32 {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let mut wq: *mut window_pane = ptr::null_mut();
    *i = 0 as u32;
    wq = window_pane_zfirst(w);
    while !wq.is_null() {
        if wq == wp {
            if window_pane_is_floating(wp) == 0 {
                *i += 1;
            }
            return 0 as i32;
        }
        if window_pane_is_floating(wq) != 0 {
            *i += 1;
        }
        wq = window_pane_znext(w, wq);
    }
    return -1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_last_index(mut wp: *mut window_pane, mut i: *mut u32) -> i32 {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let mut wq: *mut window_pane = ptr::null_mut();
    *i = 0 as u32;
    wq = window_pane_last_first(w);
    while !wq.is_null() {
        if wq == wp {
            return 0 as i32;
        }
        *i += 1;
        wq = window_pane_last_next(w, wq);
    }
    return -1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_count_panes(mut w: *mut window, mut with_floating: i32) -> u32 {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut n: u32 = 0 as u32;
    wp = window_pane_first(w);
    while !wp.is_null() {
        if with_floating != 0 || window_pane_is_floating(wp) == 0 {
            n += 1;
        }
        wp = window_pane_next(w, wp);
    }
    return n;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_destroy_panes(mut w: *mut window) {
    while let Some(key) = (*w)
        .last_panes
        .first()
        .copied()
    {
        let wp = (*w).selected_pane(Some(key));
        window_pane_stack_remove(&raw mut (*w).last_panes, wp);
    }
    while let Some(key) = (*w)
        .panes
        .first()
        .copied()
    {
        (*w).panes
            .remove(0);
        (*w).z_order
            .retain(|pane| *pane != key);
        let wp = (*w).selected_pane(Some(key));
        window_pane_destroy(wp);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_printable_flags(
    mut wl: *mut winlink,
    mut escape: i32,
) -> *const ::core::ffi::c_char {
    let winlink = &*wl;
    let mut s: *mut session = winlink.session();
    let session = &*s;
    static mut flags: [::core::ffi::c_char; 32] = [0; 32];
    let mut pos: u32 = 0 as u32;
    if (*wl).flags & WINLINK_ACTIVITY != 0 {
        let c2rust_fresh3 = pos;
        pos += 1;
        flags[c2rust_fresh3 as usize] = '#' as ::core::ffi::c_char;
        if escape != 0 {
            let c2rust_fresh4 = pos;
            pos += 1;
            flags[c2rust_fresh4 as usize] = '#' as ::core::ffi::c_char;
        }
    }
    if (*wl).flags & WINLINK_BELL != 0 {
        let c2rust_fresh5 = pos;
        pos += 1;
        flags[c2rust_fresh5 as usize] = '!' as ::core::ffi::c_char;
    }
    if (*wl).flags & WINLINK_SILENCE != 0 {
        let c2rust_fresh6 = pos;
        pos += 1;
        flags[c2rust_fresh6 as usize] = '~' as ::core::ffi::c_char;
    }
    if wl == session.current() {
        let c2rust_fresh7 = pos;
        pos += 1;
        flags[c2rust_fresh7 as usize] = '*' as ::core::ffi::c_char;
    }
    if wl == session.last_link() {
        let c2rust_fresh8 = pos;
        pos += 1;
        flags[c2rust_fresh8 as usize] = '-' as ::core::ffi::c_char;
    }
    if server_check_marked() != 0 && wl == marked_pane_state().winlink() {
        let c2rust_fresh9 = pos;
        pos += 1;
        flags[c2rust_fresh9 as usize] = 'M' as ::core::ffi::c_char;
    }
    let linked_window = winlink.window();
    let window = &*linked_window;
    if !window
        .modal()
        .is_null()
    {
        let c2rust_fresh10 = pos;
        pos += 1;
        flags[c2rust_fresh10 as usize] = 'O' as ::core::ffi::c_char;
    }
    if window.flags & WINDOW_ZOOMED != 0 {
        let c2rust_fresh11 = pos;
        pos += 1;
        flags[c2rust_fresh11 as usize] = 'Z' as ::core::ffi::c_char;
    }
    flags[pos as usize] = '\0' as ::core::ffi::c_char;
    return &raw mut flags as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_printable_flags(mut wp: *mut window_pane) -> *const ::core::ffi::c_char {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let window = &*w;
    static mut flags: [::core::ffi::c_char; 32] = [0; 32];
    let mut pos: i32 = 0 as i32;
    if wp == window.active() {
        let c2rust_fresh12 = pos;
        pos += 1;
        flags[c2rust_fresh12 as usize] = '*' as ::core::ffi::c_char;
    }
    if wp == window_pane_last_first(w) {
        let c2rust_fresh13 = pos;
        pos += 1;
        flags[c2rust_fresh13 as usize] = '-' as ::core::ffi::c_char;
    }
    if (*wp)
        .flags
        .contains(PaneFlags::ZOOMED)
    {
        let c2rust_fresh14 = pos;
        pos += 1;
        flags[c2rust_fresh14 as usize] = 'Z' as ::core::ffi::c_char;
    }
    if window_pane_is_floating(wp) != 0 {
        let c2rust_fresh15 = pos;
        pos += 1;
        flags[c2rust_fresh15 as usize] = 'F' as ::core::ffi::c_char;
    }
    if (*wp)
        .flags
        .contains(PaneFlags::FLOATOVERZOOM)
    {
        let c2rust_fresh16 = pos;
        pos += 1;
        flags[c2rust_fresh16 as usize] = 'A' as ::core::ffi::c_char;
    }
    if wp == window.modal() {
        let c2rust_fresh17 = pos;
        pos += 1;
        flags[c2rust_fresh17 as usize] = 'O' as ::core::ffi::c_char;
    }
    flags[pos as usize] = '\0' as ::core::ffi::c_char;
    return &raw mut flags as *mut ::core::ffi::c_char;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_find_by_id_str(mut s: *const ::core::ffi::c_char) -> *mut window_pane {
    let mut errstr: *const ::core::ffi::c_char = ptr::null();
    let mut id = PaneId::new(0);
    if *s as i32 != '%' as i32 {
        return ptr::null_mut();
    }
    id = PaneId::new(strtonum(s.offset(1 as i32 as isize), 0 as i64, UINT_MAX as i64, &raw mut errstr) as u32);
    if !errstr.is_null() {
        return ptr::null_mut();
    }
    return window_pane_find_by_id(id);
}
impl window_pane {
    pub(crate) fn empty() -> Self {
        window_pane {
            id: PaneId::new(0),
            model: None,
            key: None,
            pending_lifecycle: None,
            references: 0,
            active_point: 0,
            window: None,
            options: ptr::null_mut(),
            layout_cell: None,
            saved_layout_cell: None,
            sx: 0,
            sy: 0,
            xoff: 0,
            yoff: 0,
            flags: PaneFlags::empty(),
            sync_dirty: Vec::new(),
            sb_slider_y: 0,
            sb_slider_h: 0,
            sb_auto_visible: 0,
            sb_auto_hover: 0,
            scrollbar_deadline_order: None,
            argv: Vec::new(),
            shell: None,
            cwd: None,
            pid: 0,
            tty: CString::default(),
            status: 0,
            dead_time: None,
            wait_item: ptr::null_mut(),
            editor: ptr::null_mut(),
            output_generation: 0,
            last_output_time: 0,
            last_prompt_time: 0,
            cmd_start_time: 0,
            cmd_end_time: 0,
            cmd_status: 0,
            endpoint: EndpointHandle::NULL,
            offset: window_pane_offset {
                used: 0,
            },
            base_offset: 0,
            resize_queue: window_pane_resizes {
                tqh_first: ptr::null_mut(),
                tqh_last: ptr::null_mut(),
            },
            resize_deadline_order: None,
            sync_deadline_order: None,
            ictx: None,
            cached_gc: Cell::ZEROED,
            cached_active_gc: Cell::ZEROED,
            cached_dim: 0,
            cached_active_dim: 0,
            palette: ColourPalette::default(),
            last_theme: client_theme::THEME_UNKNOWN,
            border_status_line: style_line_entry {
                expanded: ptr::null_mut(),
                ranges: style_ranges {
                    tqh_first: ptr::null_mut(),
                    tqh_last: ptr::null_mut(),
                },
            },
            pipe_pid: None,
            pipe_endpoint: EndpointHandle::NULL,
            pipe_offset: window_pane_offset {
                used: 0,
            },
            screen: ptr::null_mut(),
            base: Screen::default(),
            status_screen: Screen::default(),
            modes: Vec::new(),
            searchstr: None,
            searchregex: 0,
            prompt: None,
            prompt_data: None,
            prompt_cx: 0,
            border_gc_set: 0,
            border_gc: Cell::ZEROED,
            active_border_gc_set: 0,
            active_border_gc: Cell::ZEROED,
            control_bg: None,
            control_fg: None,
            scrollbar_style: Style::default(),
            r: visible_ranges {
                ranges: ptr::null_mut(),
                used: 0,
                size: 0,
            },
        }
    }

    /// Borrowed C argument pointers for the remaining command and exec interfaces.
    pub fn argv_pointers(&self) -> Vec<*mut ::core::ffi::c_char> {
        self.argv
            .iter()
            .map(|argument| {
                argument
                    .as_ptr()
                    .cast_mut()
            })
            .collect()
    }
}

pub unsafe fn window_pane_find_by_id(id: PaneId) -> *mut window_pane {
    let mut wp = window_pane::empty();
    wp.id = id;
    return window_pane_tree_find(&raw mut wp);
}
unsafe extern "C" fn window_pane_create(
    mut w: *mut window,
    mut sx: u32,
    mut sy: u32,
    mut hlimit: u32,
) -> *mut window_pane {
    let mut host: [::core::ffi::c_char; 65] = [0; 65];
    let model = (*w)
        .model
        .expect("registered window must have a model owner");
    let mut root = Box::new(window_pane::empty());
    let wp = Box::as_mut(&mut root) as *mut window_pane;
    (*wp).model = Some(model);
    (*wp).references = 1 as i32;
    {
        let pane = &mut *wp;
        let window = &*w;
        pane.set_window(window);
    }
    let c2rust_fresh2 = next_window_pane_id;
    // Wraps like C: pane ids are a `u32` counter.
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
    window_pane_tree_insert(wp);
    (*wp).options = options_create(Some(OptionParent::PaneWindow {
        model,
        pane: key,
    }));
    (*wp).flags = PaneFlags::STYLECHANGED;
    (*wp).cmd_status = -1 as i32;
    (*wp)
        .resize_queue
        .tqh_first = ptr::null_mut();
    (*wp)
        .resize_queue
        .tqh_last = &raw mut (*wp)
        .resize_queue
        .tqh_first;
    (*wp).sx = sx;
    (*wp).sy = sy;
    (*wp).control_bg = None;
    (*wp).control_fg = None;
    (*wp).scrollbar_style = pane_scrollbar_style(model, (*wp).options);
    (*wp)
        .palette
        .update_from_options((*wp).options);
    // screen_init writes a fresh value rather than replacing the initialized default.
    ptr::drop_in_place(&raw mut (*wp).base);
    screen_init(&raw mut (*wp).base, sx, sy, hlimit);
    (*wp).screen = &raw mut (*wp).base;
    window_pane_default_cursor(wp);
    ptr::drop_in_place(&raw mut (*wp).status_screen);
    screen_init(&raw mut (*wp).status_screen, 1 as u32, 1 as u32, 0 as u32);
    style_ranges_init(
        &raw mut (*wp)
            .border_status_line
            .ranges,
    );
    if gethostname(&raw mut host as *mut ::core::ffi::c_char, size_of::<[::core::ffi::c_char; 65]>()) == 0 as i32
    {
        screen_set_title(&raw mut (*wp).base, &raw mut host as *mut ::core::ffi::c_char, false);
    }
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_wait_finish(mut wp: *mut window_pane) {
    let mut item: *mut cmdq_item = (*wp).wait_item;
    let mut c: *mut client = ptr::null_mut();
    let mut retval: i32 = 0 as i32;
    if item.is_null() {
        return;
    }
    (*wp).wait_item = ptr::null_mut();
    if (*wp)
        .flags
        .contains(PaneFlags::STATUSREADY)
    {
        if (*wp).status & 0x7f as i32 == 0 as i32 {
            retval = ((*wp).status & 0xff00 as i32) >> 8 as i32;
        } else if (((*wp).status & 0x7f as i32) + 1 as i32) as i8 as i32 >> 1 as i32 > 0 as i32 {
            retval = ((*wp).status & 0x7f as i32) + 128 as i32;
        }
    }
    c = cmdq_get_client(item);
    if !c.is_null()
        && (*c)
            .session
            .is_null()
    {
        (*c).retval = retval;
    }
    cmdq_continue(item);
}
unsafe extern "C" fn window_pane_free_modes(mut wp: *mut window_pane) {
    while !(*wp)
        .modes
        .is_empty()
    {
        release_mode_entry(
            (*wp)
                .modes
                .remove(0),
        );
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
    (*wp).sb_auto_hover = 0 as i32;
    window_pane_scrollbar_hide(wp);
}
unsafe fn window_pane_scrollbar_auto_hide(wp: *mut window_pane) -> i32 {
    let pane = &*wp;
    let window = &*pane.window();
    return (window.sb == PANE_SCROLLBARS_MODAL || window.sb == PANE_SCROLLBARS_AUTOHIDE) as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_overlay_visible(mut wp: *mut window_pane) -> i32 {
    return (window_pane_scrollbar_overlay(wp) != 0 && window_pane_scrollbar_visible(wp) != 0) as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_redraw(mut wp: *mut window_pane) {
    if window_pane_scrollbar_visible(wp) == 0 {
        return;
    }
    if window_pane_scrollbar_overlay_visible(wp) != 0 {
        (*wp)
            .flags
            .insert(PaneFlags::REDRAW);
        return;
    }
    (*wp)
        .flags
        .insert(PaneFlags::REDRAWSCROLLBAR);
}
unsafe fn window_pane_scrollbar_redraw_visibility(wp: *mut window_pane) {
    let pane = &*wp;
    let window_pointer = pane.window();
    redraw_invalidate_scene(window_pointer);
    (*wp)
        .flags
        .insert(PaneFlags::REDRAW);
    server_redraw_window(window_pointer);
}
unsafe extern "C" fn window_pane_destroy(mut wp: *mut window_pane) {
    window_pane_wait_finish(wp);
    spawn_editor_finish(wp);
    window_pane_tree_remove(wp);
    (*wp)
        .flags
        .insert(PaneFlags::DESTROYED);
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
    drop(
        (*wp)
            .ictx
            .take(),
    );
    let model = (*wp)
        .model
        .expect("registered pane has no model handle");
    let key = (*wp)
        .key
        .expect("registered pane has no model key");
    model.remove_deadline_owner(DeadlineOwner::Pane(key));
    window_pane_clear_resizes(wp, ptr::null_mut());
}

unsafe fn window_pane_finish_destroy(wp: *mut window_pane) {
    window_pane_remove_ref(wp, b"window_pane_destroy\0".as_ptr() as *const ::core::ffi::c_char);
}
unsafe extern "C" fn window_pane_free(mut wp: *mut window_pane) {
    let model = (*wp)
        .model
        .expect("registered pane must have a model owner");
    let key = (*wp)
        .key
        .expect("registered pane must have a key");
    let parent = (*wp).window;
    log_debug(
        b"pane %%%u freed (%d references)\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp)
            .id
            .get(),
        (*wp).references,
    );
    screen_free(&raw mut (*wp).status_screen);
    screen_free(&raw mut (*wp).base);
    free(
        (*wp)
            .r
            .ranges as *mut ::core::ffi::c_void,
    );
    options_free((*wp).options);
    style_ranges_free(
        &raw mut (*wp)
            .border_status_line
            .ranges,
    );
    free(
        (*wp)
            .border_status_line
            .expanded as *mut ::core::ffi::c_void,
    );
    let root = model.with_registry(|registry| registry.remove_pane(key));
    let Some(root) = root else {
        fatalx(b"failed to remove pane root\0".as_ptr() as *const ::core::ffi::c_char);
    };
    if !ptr::eq(Box::as_ref(&root) as *const window_pane, wp.cast_const()) {
        fatalx(b"pane root pointer mismatch\0".as_ptr() as *const ::core::ffi::c_char);
    }
    drop(root);
    if let Some(window_key) = parent {
        let destroyed = model.with_registry(|registry| {
            registry
                .window_storage(window_key)
                .expect("pane parent storage must outlive pane")
                .destroyed
        });
        if destroyed {
            let removed = model.with_registry(|registry| registry.take_destroyed_window_if_orphaned(window_key));
            match removed {
                Ok(Some(root)) => drop(root),
                Ok(None) => {}
                Err(_) => fatalx(b"failed to remove window root\0".as_ptr() as *const ::core::ffi::c_char),
            }
        }
    }
}
/// Native endpoint of the pane PTY, if the pane has one.
pub(crate) unsafe fn window_pane_endpoint<'a>(wp: *mut window_pane) -> Option<&'a mut NativeEndpoint> {
    let endpoint = (*wp)
        .endpoint
        .get();
    if endpoint.is_null() { None } else { Some(&mut *endpoint) }
}

/// Raw descriptor borrowed from the pane endpoint; absence replaces the old -1 sentinel.
pub(crate) unsafe fn window_pane_fd(wp: *mut window_pane) -> Option<i32> {
    window_pane_endpoint(wp)?
        .descriptor()
        .map(|descriptor| descriptor.as_raw_fd())
}

pub(crate) unsafe fn window_pane_pipe_endpoint<'a>(wp: *mut window_pane) -> Option<&'a mut NativeEndpoint> {
    let endpoint = (*wp)
        .pipe_endpoint
        .get();
    if endpoint.is_null() { None } else { Some(&mut *endpoint) }
}

/// Raw descriptor borrowed from the pane's pipe endpoint.
pub(crate) unsafe fn window_pane_pipe_fd(wp: *mut window_pane) -> Option<i32> {
    window_pane_pipe_endpoint(wp)?
        .descriptor()
        .map(|descriptor| descriptor.as_raw_fd())
}

/// Pointer passed to the remaining C-shaped parser interfaces, owned by the pane.
pub(crate) unsafe fn window_pane_parser(wp: *mut window_pane) -> *mut InputParser {
    (*wp)
        .ictx
        .as_deref_mut()
        .map_or(ptr::null_mut(), |parser| parser)
}

/// Bytes read from the PTY and not yet drained by the minimum consumer
/// (upstream: EVBUFFER_LENGTH of the pane bufferevent input).
pub(crate) unsafe fn window_pane_input_len(wp: *mut window_pane) -> usize {
    window_pane_endpoint(wp).map_or(0, |endpoint| {
        endpoint
            .ingress
            .len()
    })
}

pub(crate) unsafe fn window_pane_drain_input(wp: *mut window_pane, len: usize) {
    if let Some(endpoint) = window_pane_endpoint(wp) {
        let len = len.min(
            endpoint
                .ingress
                .len(),
        );
        endpoint
            .ingress
            .drain(..len);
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

pub(crate) unsafe fn window_pane_write_raw(wp: *mut window_pane, data: *const ::core::ffi::c_void, len: usize) {
    if len != 0 && !data.is_null() {
        window_pane_write(wp, ::core::slice::from_raw_parts(data.cast::<u8>(), len));
    }
}

/// Bytes queued for the pipe-pane child but not yet written.
pub(crate) unsafe fn window_pane_pipe_queue(wp: *mut window_pane) -> usize {
    window_pane_pipe_endpoint(wp).map_or(0, |endpoint| endpoint.pending_write_bytes())
}

/// One quantum of PTY output arrived: fan out to the pipe, control clients and
/// the display, then close the read gate until the minimum consumer offset is
/// recomputed (upstream window_pane_read_callback + bufferevent_disable).
unsafe fn window_pane_read_turn(wp: *mut window_pane) {
    let mut wpo: *mut window_pane_offset = &raw mut (*wp).pipe_offset;
    let mut new_data: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut new_size: usize = 0;
    let mut c: *mut client = ptr::null_mut();
    if window_pane_pipe_fd(wp).is_some() {
        new_data = window_pane_get_new_data(wp, wpo, &raw mut new_size) as *mut ::core::ffi::c_char;
        if new_size > 0 as usize {
            #[cfg(soma_internal_resource_probe)]
            let probe_pipe_before = window_pane_pipe_queue(wp);
            if let Some(pipe) = window_pane_pipe_endpoint(wp) {
                pipe.write(::core::slice::from_raw_parts(new_data.cast::<u8>(), new_size));
            }
            #[cfg(soma_internal_resource_probe)]
            crate::runtime::probe::observe_pipe_enqueue(
                (*wp)
                    .id
                    .get(),
                new_size,
                probe_pipe_before,
                window_pane_pipe_queue(wp),
            );
            window_pane_update_used_data(wp, wpo, new_size);
        }
    }
    log_debug(
        b"%%%u has %zu bytes\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp)
            .id
            .get(),
        window_pane_input_len(wp),
    );
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(*c)
            .session
            .is_null()
            && (*c).flags & CLIENT_CONTROL as u64 != 0
        {
            control_write_output(c, wp);
        }
        c = (*c)
            .entry
            .tqe_next;
    }
    input_parse_pane(wp);
    window_pane_set_read_enabled(wp, false);
}

/// Route an endpoint event to the pane owning `source`. Returns false when no
/// pane PTY matches.
pub(crate) unsafe fn window_pane_endpoint_event(
    io: &mut IoContext<'_>,
    source: ResourceEpoch,
    event: &EndpointEvent,
) -> bool {
    let model = io.model_handle();
    let panes = model.with_registry(|registry| registry.pane_pointers());
    for wp in panes {
        if let Some(endpoint) = window_pane_endpoint(wp)
            && endpoint.is_source(source)
        {
            match event {
                EndpointEvent::Output => {
                    #[cfg(feature = "usdt-probes")]
                    crate::runtime::trace::probes::pane__output__consumed!(|| (
                        source
                            .resource()
                            .slot(),
                        source
                            .resource()
                            .generation(),
                        source
                            .epoch()
                            .get(),
                    ));
                    window_pane_read_turn(wp);
                }
                EndpointEvent::WriteProgress {
                    ..
                } => {}
                EndpointEvent::Terminal {
                    ..
                } => {
                    log_debug(
                        b"%%%u error\0".as_ptr() as *const ::core::ffi::c_char,
                        (*wp)
                            .id
                            .get(),
                    );
                    (*wp)
                        .flags
                        .insert(PaneFlags::EXITED);
                    if window_pane_destroy_ready(wp) != 0 {
                        server_destroy_pane(wp, 1 as i32);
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
    let pane = &*wp;
    let window = pane.window();
    let pane_key = pane
        .key
        .expect("registered pane must have a key");
    if !window.is_null()
        && let Some(pending) = window_pending_lifecycle(window)
    {
        pending
            .queued
            .push_back(WindowQueuedAction::Pane {
                pane: pane_key,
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
    let action = PaneCloseAction::ServerDestroy {
        notify,
    };
    let pane = &*wp;
    let window = pane.window();
    let pane_key = pane
        .key
        .expect("registered pane must have a key");
    if !window.is_null()
        && let Some(pending) = window_pending_lifecycle(window)
    {
        pending
            .queued
            .push_back(WindowQueuedAction::Pane {
                pane: pane_key,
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
    let pane = &*wp;
    let window = pane.window();
    let pane_key = pane
        .key
        .expect("registered pane must have a key");
    if let Some(pending) = window_pending_lifecycle(window) {
        pending
            .queued
            .push_back(WindowQueuedAction::Pane {
                pane: pane_key,
                action,
            });
        return PaneLifecycleResult::Pending;
    }
    window_pane_enqueue_lifecycle(wp, action)
}

pub(crate) unsafe fn window_pane_request_pipe_close(wp: *mut window_pane) -> PaneLifecycleResult {
    if (*wp)
        .pending_lifecycle
        .is_some()
    {
        return PaneLifecycleResult::Pending;
    }
    window_pane_enqueue_lifecycle(wp, PaneCloseAction::PipeClose)
}

pub(crate) unsafe fn window_pane_request_pipe_command(
    wp: *mut window_pane,
    request: OwnedPipePaneRequest,
) -> PaneLifecycleResult {
    let action = PaneCloseAction::PipeCommand(request);
    let pane = &*wp;
    let window = pane.window();
    let pane_key = pane
        .key
        .expect("registered pane must have a key");
    if !window.is_null()
        && let Some(pending) = window_pending_lifecycle(window)
    {
        pending
            .queued
            .push_back(WindowQueuedAction::Pane {
                pane: pane_key,
                action,
            });
        return PaneLifecycleResult::Pending;
    }
    window_pane_enqueue_lifecycle(wp, action)
}

pub(crate) unsafe fn window_pane_respawn_needs_close(wp: *mut window_pane) -> bool {
    let pane = &*wp;
    if pane
        .pending_lifecycle
        .is_some()
        || !pane
            .endpoint
            .get()
            .is_null()
        || !pane
            .pipe_endpoint
            .get()
            .is_null()
    {
        return true;
    }
    let window_pointer = pane.window();
    if window_pointer.is_null() {
        return false;
    }
    let window = &*window_pointer;
    !window
        .pending_lifecycle
        .is_null()
}

pub(crate) unsafe fn window_respawn_needs_close(w: *mut window) -> bool {
    if !(*w)
        .pending_lifecycle
        .is_null()
    {
        return true;
    }
    let mut pane = window_pane_first(w);
    while !pane.is_null() {
        if (*pane)
            .pending_lifecycle
            .is_some()
            || !(*pane)
                .endpoint
                .get()
                .is_null()
            || !(*pane)
                .pipe_endpoint
                .get()
                .is_null()
        {
            return true;
        }
        pane = window_pane_next(w, pane);
    }
    false
}

unsafe fn window_pane_enqueue_lifecycle(wp: *mut window_pane, action: PaneCloseAction) -> PaneLifecycleResult {
    if let Some(pending) = (*wp)
        .pending_lifecycle
        .as_mut()
    {
        pending
            .queued
            .push_back(action);
        return PaneLifecycleResult::Pending;
    }
    let close = action.close_set(wp);
    (*wp).pending_lifecycle = Some(crate::platform::opaque::OpaqueBox::new(PanePendingLifecycle {
        pane: (*wp)
            .key
            .expect("registered pane must have a key"),
        close: Some(close),
        action: Some(action),
        queued: VecDeque::new(),
    }));
    PaneLifecycleResult::Pending
}

pub(crate) unsafe fn window_request_respawn(w: *mut window, request: OwnedRespawnRequest) {
    if let Some(pending) = window_pending_lifecycle(w) {
        pending
            .queued
            .push_back(WindowQueuedAction::Respawn(request));
        return;
    }
    window_add_ref(w, b"window lifecycle\0".as_ptr() as *const ::core::ffi::c_char);
    (*w).pending_lifecycle = Box::into_raw(Box::new(WindowPendingLifecycle {
        window: (*w)
            .key
            .expect("registered window must have a key"),
        close: None,
        respawn: Some(request),
        queued: VecDeque::new(),
    }))
    .cast();
}

unsafe fn window_pane_finish_close_set(wp: *mut window_pane, close: PaneCloseSet) {
    if !close
        .pane
        .is_null()
    {
        if (*wp)
            .endpoint
            .get()
            == close.pane
        {
            (*wp).endpoint = EndpointHandle::NULL;
        }
        drop(Box::from_raw(close.pane));
    }
    if !close
        .pipe
        .is_null()
        && close.pipe != close.pane
    {
        #[cfg(soma_internal_resource_probe)]
        crate::runtime::probe::observe_pipe_before_free(
            (*wp)
                .id
                .get(),
            window_pane_pipe_queue(wp),
        );
        if (*wp)
            .pipe_endpoint
            .get()
            == close.pipe
        {
            (*wp).pipe_endpoint = EndpointHandle::NULL;
        }
        drop(Box::from_raw(close.pipe));
    }
}

unsafe fn window_pane_lifecycle_step(
    wp: *mut window_pane,
    io: &mut IoContext<'_>,
) -> Option<PaneLifecycleCompletion> {
    let Some(pending) = (*wp)
        .pending_lifecycle
        .as_mut()
    else {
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
                pending
                    .action
                    .as_ref(),
                Some(PaneCloseAction::PipeClose | PaneCloseAction::PipeCommand(_))
            ) {
                return None;
            }
            match error {
                EndpointCloseError::ContinuationRegistration(_) => (false, false),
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
    let mut wp = window_pane_first(w);
    while !wp.is_null() {
        owners.push(WindowCloseOwner {
            pane: (*wp)
                .key
                .expect("registered pane must have a key"),
            close: PaneCloseSet::from_owner(wp),
        });
        wp = window_pane_next(w, wp);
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
    let mut wp = window_pane_first(w);
    while !wp.is_null() {
        if (*wp)
            .pending_lifecycle
            .is_some()
        {
            return true;
        }
        wp = window_pane_next(w, wp);
    }
    false
}

unsafe fn window_advance_lifecycle(w: *mut window, io: &mut IoContext<'_>) {
    loop {
        let next = window_pending_lifecycle(w).and_then(|pending| {
            pending
                .queued
                .pop_front()
        });
        match next {
            Some(WindowQueuedAction::Respawn(request)) => {
                let pending = window_pending_lifecycle(w).expect("window lifecycle disappeared while advancing");
                pending.respawn = Some(request);
                pending.close = None;
                return;
            }
            Some(WindowQueuedAction::Pane {
                pane,
                action,
            }) => {
                let model = (*w)
                    .model
                    .expect("registered window must have a model owner");
                let pane = model.with_registry(|registry| {
                    registry
                        .pane_mut(pane)
                        .map(|pane| pane as *mut window_pane)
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
                        PaneCloseAction::ServerDestroy {
                            ..
                        }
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
    if pending
        .respawn
        .is_none()
        || window_has_pending_pane_lifecycle(w)
    {
        return;
    }
    if pending
        .close
        .is_none()
    {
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
        .and_then(|pending| {
            pending
                .queued
                .pop_front()
        });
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
            PaneCloseAction::ServerDestroy {
                ..
            }
            | PaneCloseAction::FinalFree
            | PaneCloseAction::PipeClose => {}
        }
    }
    window_pane_finish_destroy(wp);
}

/// Drive pane-owned endpoint close barriers outside the registry borrow.
pub(crate) unsafe fn window_pane_lifecycle_dispatch(io: &mut IoContext<'_>) {
    let model = io.model_handle();
    let window_roots: Vec<_> = (*(&raw const WINDOWS))
        .values()
        .copied()
        .collect();
    for window in window_roots {
        window_respawn_lifecycle_step(window, io);
    }
    let panes = model.with_registry(|registry| registry.pane_pointers());
    let mut completed = Vec::new();
    for wp in panes {
        let pane = &*wp;
        let should_open = if pane
            .flags
            .contains(PaneFlags::DESTROYED)
            || pane
                .pending_lifecycle
                .is_some()
        {
            false
        } else {
            let window_pointer = pane.window();
            if window_pointer.is_null() {
                true
            } else {
                let window = &*window_pointer;
                window
                    .pending_lifecycle
                    .is_null()
            }
        };
        if should_open {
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
            registry
                .pane(completion.key)
                .is_some_and(|pane| {
                    ptr::eq(
                        pane as *const window_pane,
                        completion
                            .pane
                            .cast_const(),
                    )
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
            PaneCloseAction::ServerDestroy {
                notify,
            } => {
                crate::app::server_fn::server_destroy_pane_after_close(completion.pane, notify as i32);
                destroyed = (*completion.pane)
                    .flags
                    .contains(PaneFlags::DESTROYED);
            }
            PaneCloseAction::FinalFree => destroyed = true,
            PaneCloseAction::Respawn(request) => {
                let _ = commit_respawn_request(request, io);
            }
            PaneCloseAction::PipeClose => {
                if completion.close_succeeded && window_pane_destroy_ready(completion.pane) != 0 {
                    crate::app::server_fn::server_destroy_pane_after_close(completion.pane, 1);
                    destroyed = (*completion.pane)
                        .flags
                        .contains(PaneFlags::DESTROYED);
                }
            }
            PaneCloseAction::PipeCommand(request) => {
                if !completion.close_succeeded {
                    let _ = fail_pipe_pane_close(request, io);
                } else if window_pane_destroy_ready(completion.pane) != 0 {
                    crate::app::server_fn::server_destroy_pane_after_close(completion.pane, 1);
                    destroyed = (*completion.pane)
                        .flags
                        .contains(PaneFlags::DESTROYED);
                    let _ = complete_pipe_pane_request(request, Ok(CmdFlow::Normal), io);
                } else {
                    let _ = commit_pipe_pane_request(request, completion.pane, io);
                }
            }
        }
        let still_owned = model.with_registry(|registry| {
            registry
                .pane(completion.key)
                .is_some_and(|pane| {
                    ptr::eq(
                        pane as *const window_pane,
                        completion
                            .pane
                            .cast_const(),
                    )
                })
        });
        if still_owned && destroyed {
            window_pane_finish_destroyed_lifecycle(completion.pane, io);
        } else if still_owned {
            window_pane_advance_lifecycle(completion.pane);
        }
    }
}

pub unsafe fn window_pane_set_event(wp: *mut window_pane, descriptor: Option<OwnedFd>) {
    // Empty panes have parser state but no descriptor or endpoint.
    if let Some(descriptor) = descriptor {
        (*wp).endpoint =
            EndpointHandle::new(NativeEndpoint::create(descriptor, ModelLink::Pane((*wp).id), true, true));
    }
    (*wp).ictx = Some(Box::from_raw(input_init(
        (*wp)
            .model
            .expect("registered pane has no model handle"),
        wp,
        &raw mut (*wp).palette,
        ptr::null_mut(),
    )));
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_clear_resizes(
    mut wp: *mut window_pane,
    mut except: *mut window_pane_resize,
) {
    let mut r: *mut window_pane_resize = ptr::null_mut();
    let mut r1: *mut window_pane_resize = ptr::null_mut();
    r = (*wp)
        .resize_queue
        .tqh_first;
    while !r.is_null() && {
        r1 = (*r)
            .entry
            .tqe_next;
        1 as i32 != 0
    } {
        if r != except {
            let resize = &mut *r;
            if !resize
                .entry
                .tqe_next
                .is_null()
            {
                let next_resize = &mut *resize
                    .entry
                    .tqe_next;
                next_resize
                    .entry
                    .tqe_prev = resize
                    .entry
                    .tqe_prev;
            } else {
                let pane = &mut *wp;
                pane.resize_queue
                    .tqh_last = resize
                    .entry
                    .tqe_prev;
            }
            *resize
                .entry
                .tqe_prev = resize
                .entry
                .tqe_next;
            free(r as *mut ::core::ffi::c_void);
        }
        r = r1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_resize(mut wp: *mut window_pane, mut sx: u32, mut sy: u32) {
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let mut r: *mut window_pane_resize = ptr::null_mut();
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    if sx == (*wp).sx && sy == (*wp).sy {
        return;
    }
    screen_write_stop_sync(wp);
    r = xmalloc(size_of::<window_pane_resize>()) as *mut window_pane_resize;
    (*r).sx = sx;
    (*r).sy = sy;
    (*r).osx = (*wp).sx;
    (*r).osy = (*wp).sy;
    (*r).entry
        .tqe_next = ptr::null_mut();
    (*r).entry
        .tqe_prev = (*wp)
        .resize_queue
        .tqh_last;
    *(*wp)
        .resize_queue
        .tqh_last = r;
    (*wp)
        .resize_queue
        .tqh_last = &raw mut (*r)
        .entry
        .tqe_next;
    (*wp).sx = sx;
    (*wp).sy = sy;
    log_debug(
        b"%s: %%%u resize %ux%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pane_resize\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp)
            .id
            .get(),
        sx,
        sy,
    );
    screen_resize(
        &raw mut (*wp).base,
        sx,
        sy,
        (*wp)
            .base
            .saved_grid
            .is_none(),
    );
    wme = (*wp).current_mode();
    if !wme.is_null() {
        window_mode_call(wme, |mode| mode.resize(wme, sx, sy));
    }
    ep = event_payload_create();
    cmd_find_from_pane(&mut target, wp, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    let pane = &*wp;
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, pane.window());
    event_payload_set_uint(ep, b"width\0".as_ptr() as *const ::core::ffi::c_char, sx);
    event_payload_set_uint(ep, b"height\0".as_ptr() as *const ::core::ffi::c_char, sy);
    event_payload_set_uint(ep, b"old_width\0".as_ptr() as *const ::core::ffi::c_char, (*r).osx);
    event_payload_set_uint(ep, b"old_height\0".as_ptr() as *const ::core::ffi::c_char, (*r).osy);
    events_fire(b"pane-resized\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_set_mode(
    mut wp: *mut window_pane,
    mut swp: *mut window_pane,
    mut mode: *const WindowModeDescriptor,
    mut item: *mut cmdq_item,
    mut fs: *const cmd_find_state,
    mut args: *mut Args,
) -> i32 {
    let wme: *mut window_mode_entry;
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let mut name: *const ::core::ffi::c_char = (*mode)
        .name
        .as_ptr();
    let mut oname: *const ::core::ffi::c_char = ptr::null();
    if !pane
        .modes
        .is_empty()
    {
        let current_mode_pointer = pane.current_mode();
        let current_mode = &*current_mode_pointer;
        if ptr::eq(current_mode.mode, &*mode) {
            return 1 as i32;
        }
        let current_descriptor = &*current_mode.mode;
        if current_descriptor.flags & WINDOW_MODE_NO_STACK != 0 {
            window_pane_reset_mode(wp);
        }
    }
    let pane = &*wp;
    if !pane
        .modes
        .is_empty()
    {
        let current_mode = &*pane.current_mode();
        let current_descriptor = &*current_mode.mode;
        oname = current_descriptor
            .name
            .as_ptr();
    }
    let existing = (*wp)
        .modes
        .iter()
        .position(|&entry| ptr::eq((*entry).mode, &*mode));
    if let Some(index) = existing {
        wme = (*wp)
            .modes
            .remove(index);
        (*wp)
            .modes
            .insert(0, wme);
    } else {
        wme = new_mode_entry(wp, swp, &*mode);
        (*wme).instance = Some(
            (*wp)
                .model
                .expect("mode pane must have a core owner")
                .allocate_mode_instance()
                .unwrap_or_else(|_| {
                    fatalx(
                        b"mode identity exhausted\0"
                            .as_ptr()
                            .cast(),
                    )
                }),
        );
        (*wp)
            .modes
            .insert(0, wme);
        let (state, screen) = ((*wme)
            .mode
            .init)(wme, item, fs, args);
        (*wme).screen = screen;
        (*wme).state = Some(state);
        if (*wme)
            .screen
            .is_null()
        {
            let index = (*wp)
                .modes
                .iter()
                .position(|&entry| entry == wme)
                .expect("initializing mode remains in the stack");
            (*wp)
                .modes
                .remove(index);
            drop(Box::from_raw(wme));
            return 1 as i32;
        }
    }
    (*wme).kill = if !args.is_null() {
        args_has(args, 'k' as u8)
    } else {
        0 as i32
    };
    (*wp).screen = (*wme).screen;
    (*wp)
        .flags
        .insert(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::CHANGED);
    layout_fix_panes(&mut *w, None);
    server_redraw_window_borders(w);
    server_status_window(w);
    window_fire_pane_mode_changed(
        b"pane-mode-entered\0".as_ptr() as *const ::core::ffi::c_char,
        wp,
        oname,
        name,
        1 as i32,
    );
    window_fire_pane_mode_changed(
        b"pane-mode-changed\0".as_ptr() as *const ::core::ffi::c_char,
        wp,
        oname,
        name,
        1 as i32,
    );
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_reset_mode(mut wp: *mut window_pane) {
    let wme: *mut window_mode_entry;
    let next: *mut window_mode_entry;
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let mut kill: i32 = 0;
    let mut name: *const ::core::ffi::c_char = ptr::null();
    let mut p: *const ::core::ffi::c_char = ptr::null();
    if (*wp)
        .modes
        .is_empty()
    {
        return;
    }
    wme = (*wp)
        .modes
        .remove(0);
    p = (*wme)
        .mode
        .name
        .as_ptr();
    kill = (*wme).kill;
    release_mode_entry(wme);
    let pane = &*wp;
    next = pane.current_mode();
    if next.is_null() {
        (*wp)
            .flags
            .remove(PaneFlags::UNSEENCHANGES);
        log_debug(
            b"%s: no next mode\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_pane_reset_mode\0".as_ptr() as *const ::core::ffi::c_char,
        );
        (*wp).screen = &raw mut (*wp).base;
    } else {
        log_debug(
            b"%s: next mode is %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_pane_reset_mode\0".as_ptr() as *const ::core::ffi::c_char,
            (*next)
                .mode
                .name
                .as_ptr(),
        );
        (*wp).screen = (*next).screen;
        window_mode_call(next, |mode| mode.resize(next, (*wp).sx, (*wp).sy));
    }
    name = if next.is_null() {
        ptr::null()
    } else {
        (*next)
            .mode
            .name
            .as_ptr()
    };
    (*wp)
        .flags
        .insert(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::CHANGED);
    layout_fix_panes(&mut *w, None);
    server_redraw_window_borders(w);
    server_status_window(w);
    window_fire_pane_mode_changed(
        b"pane-mode-exited\0".as_ptr() as *const ::core::ffi::c_char,
        wp,
        p,
        name,
        0 as i32,
    );
    window_fire_pane_mode_changed(
        b"pane-mode-changed\0".as_ptr() as *const ::core::ffi::c_char,
        wp,
        p,
        name,
        0 as i32,
    );
    if kill != 0 {
        server_kill_pane(wp);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_reset_mode_all(mut wp: *mut window_pane) {
    while !(*wp)
        .modes
        .is_empty()
    {
        window_pane_reset_mode(wp);
    }
}
unsafe fn window_pane_prompt_free_callback(wpp: *mut window_pane_prompt, on_free: Option<Box<dyn FnOnce()>>) {
    let wp = window_pane_find_by_id(PaneId::new((*wpp).wp_id));
    if !wp.is_null()
        && (*wp)
            .prompt_data
            .as_deref_mut()
            .is_some_and(|data| ptr::eq(data, wpp))
    {
        let _ = (*wp)
            .prompt_data
            .take()
            .map(Box::into_raw);
    }
    if let Some(on_free) = on_free {
        on_free();
    }
    drop(Box::from_raw(wpp));
}
/// Keeps the pane prompt's callback and teardown tied to the prompt lifetime.
pub unsafe fn window_pane_set_prompt(
    mut wp: *mut window_pane,
    mut c: *mut client,
    mut fs: *const cmd_find_state,
    mut msg: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
    mut inputcb: status_prompt_input_cb,
    on_free: Option<Box<dyn FnOnce()>>,
    mut flags: i32,
    mut r#type: prompt_type,
) {
    let mut s: *mut session = ptr::null_mut();
    let mut pd: prompt_create_data = prompt_create_data {
        core: (*wp)
            .model
            .expect("prompt pane missing core handle"),
        fs: ptr::null(),
        prompt: ptr::null(),
        input: ptr::null(),
        r#type: prompt_type::PROMPT_TYPE_COMMAND,
        flags: 0,
        style: Cell::ZEROED,
        command_style: Cell::ZEROED,
        style_str: ptr::null(),
        command_style_str: ptr::null(),
        cstyle: CursorStyle::Default,
        command_cstyle: CursorStyle::Default,
        ccolour: Colour::Basic(AnsiColour::Black),
        command_ccolour: Colour::Basic(AnsiColour::Black),
        cmode: ScreenMode::empty(),
        command_cmode: ScreenMode::empty(),
        message_format: ptr::null(),
        keys: 0,
        word_separators: ptr::null(),
        callbacks: None,
    };
    if !c.is_null() {
        s = (*c).session;
    }
    window_pane_clear_prompt(wp);
    let mut data = Box::new(window_pane_prompt {
        wp_id: (*wp)
            .id
            .get(),
        c,
        r#type,
    });
    let wpp = data.as_mut() as *mut window_pane_prompt;
    prompt_set_options(&raw mut pd, s);
    pd.fs = fs;
    pd.prompt = msg;
    pd.input = input;
    pd.r#type = r#type;
    pd.flags = flags;
    pd.callbacks = Some(PromptCallbacks {
        input: Box::new(move |s, key| inputcb((*wpp).c, s, key)),
        on_free: Some(Box::new(move || window_pane_prompt_free_callback(wpp, on_free))),
    });
    (*wp).prompt = Some(Box::from_raw(prompt_create(&mut pd)));
    (*wp).prompt_data = Some(data);
    (*wp)
        .flags
        .insert(PaneFlags::REDRAW);
    prompt_incremental_start((*wp).prompt_ptr());
    window_fire_pane_prompt(b"pane-prompt-opened\0".as_ptr() as *const ::core::ffi::c_char, wp, r#type);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_clear_prompt(mut wp: *mut window_pane) {
    let Some(prompt) = (*wp)
        .prompt
        .take()
    else {
        return;
    };
    let r#type = (*wp)
        .prompt_data
        .as_ref()
        .map_or(prompt_type::PROMPT_TYPE_INVALID, |data| data.r#type);
    // The free callback may run after the pane leaves the public index.
    if let Some(data) = (*wp)
        .prompt_data
        .take()
    {
        let _ = Box::into_raw(data);
    }
    prompt_free(Box::into_raw(prompt));
    (*wp)
        .flags
        .insert(PaneFlags::REDRAW);
    if !(*wp)
        .flags
        .contains(PaneFlags::DESTROYED)
    {
        window_fire_pane_prompt(b"pane-prompt-closed\0".as_ptr() as *const ::core::ffi::c_char, wp, r#type);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_has_prompt(mut wp: *mut window_pane) -> i32 {
    return (*wp)
        .prompt
        .is_some() as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_update_prompt(
    mut wp: *mut window_pane,
    mut msg: *const ::core::ffi::c_char,
    mut input: *const ::core::ffi::c_char,
) {
    if (*wp)
        .prompt
        .is_some()
    {
        prompt_update((*wp).prompt_ptr(), msg, input);
        (*wp)
            .flags
            .insert(PaneFlags::REDRAW);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_prompt_key(
    mut wp: *mut window_pane,
    mut c: *mut client,
    mut key: Key,
    mut m: *mut MouseEvent,
) -> prompt_key_result {
    let prompt: *mut prompt = (*wp).prompt_ptr();
    let wpp: *mut window_pane_prompt = (*wp)
        .prompt_data
        .as_deref_mut()
        .map_or(ptr::null_mut(), |data| data);
    let mut result: prompt_key_result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    let mut wp_id: u32 = (*wp)
        .id
        .get();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut py: u32 = 0;
    let mut redraw: i32 = 0 as i32;
    if prompt.is_null() {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    if !wpp.is_null() {
        (*wpp).c = c;
    }
    if key.is_mouse() {
        if m.is_null()
            || (*m).button & MOUSE_MASK_BUTTONS as u32 != MOUSE_BUTTON_1 as u32
            || (*m).button & MOUSE_MASK_DRAG as u32 != 0
            || (*m).button & MOUSE_MASK_BUTTONS as u32 == 3 as u32
            || cmd_mouse_at(wp, m, &raw mut x, &raw mut y, 0 as i32) != 0 as i32
        {
            result = prompt_key_result::PROMPT_KEY_NOT_HANDLED;
        } else {
            if !c.is_null() && status_at_line(c) == 0 as i32 {
                py = 0 as u32;
            } else {
                py = (*wp).sy - 1;
            }
            if y == py {
                result = prompt_mouse(prompt, x, 0 as u32, (*wp).sx, &raw mut redraw);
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
    if !wpp.is_null()
        && (*wp)
            .prompt_data
            .as_deref_mut()
            .is_some_and(|data| ptr::eq(data, wpp))
    {
        (*wpp).c = ptr::null_mut();
    }
    if ptr::addr_eq((*wp).prompt_ptr(), prompt)
        && (result.0 == prompt_key_result::PROMPT_KEY_CLOSE.0 || prompt_closed(prompt) != 0)
    {
        window_pane_clear_prompt(wp);
    }
    if redraw != 0 || !ptr::addr_eq((*wp).prompt_ptr(), prompt) {
        (*wp)
            .flags
            .insert(PaneFlags::REDRAW);
    }
    return result;
}
unsafe extern "C" fn window_pane_copy_paste(
    mut wp: *mut window_pane,
    mut buf: *mut ::core::ffi::c_char,
    mut len: usize,
) {
    let mut r#loop: *mut window_pane = ptr::null_mut();
    let pane = &*wp;
    let window = pane.window();
    r#loop = window_pane_first(window);
    while !r#loop.is_null() {
        if r#loop != wp
            && (*r#loop)
                .modes
                .is_empty()
            && window_pane_fd(r#loop).is_some()
            && !(*r#loop)
                .flags
                .contains(PaneFlags::INPUTOFF)
            && window_pane_is_visible(r#loop) != 0
            && options_get_number(
                (*r#loop).options,
                b"synchronize-panes\0".as_ptr() as *const ::core::ffi::c_char,
            ) != 0
        {
            log_debug(
                b"%s: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_copy_paste\0".as_ptr() as *const ::core::ffi::c_char,
                len as i32,
                buf,
            );
            window_pane_write_raw(r#loop, buf as *const ::core::ffi::c_void, len);
        }
        r#loop = window_pane_next(window, r#loop);
    }
}
unsafe extern "C" fn window_pane_copy_key(mut wp: *mut window_pane, mut key: Key) {
    let mut r#loop: *mut window_pane = ptr::null_mut();
    let pane = &*wp;
    let window = pane.window();
    r#loop = window_pane_first(window);
    while !r#loop.is_null() {
        if r#loop != wp
            && (*r#loop)
                .modes
                .is_empty()
            && window_pane_fd(r#loop).is_some()
            && !(*r#loop)
                .flags
                .contains(PaneFlags::INPUTOFF)
            && window_pane_is_visible(r#loop) != 0
            && options_get_number(
                (*r#loop).options,
                b"synchronize-panes\0".as_ptr() as *const ::core::ffi::c_char,
            ) != 0
        {
            let _ = input_key_pane(r#loop, key, None);
        }
        r#loop = window_pane_next(window, r#loop);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_paste(
    mut wp: *mut window_pane,
    mut key: Key,
    mut buf: *mut ::core::ffi::c_char,
    mut len: usize,
) {
    if !(*wp)
        .modes
        .is_empty()
    {
        return;
    }
    if window_pane_fd(wp).is_none()
        || (*wp)
            .flags
            .contains(PaneFlags::INPUTOFF)
    {
        return;
    }
    let pane = &*wp;
    let screen = &*pane.screen;
    if key.is_paste()
        && !screen
            .mode
            .contains(ScreenMode::BRACKET_PASTE)
    {
        return;
    }
    log_debug(
        b"%s: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        b"window_pane_paste\0".as_ptr() as *const ::core::ffi::c_char,
        len as i32,
        buf,
    );
    window_pane_write_raw(wp, buf as *const ::core::ffi::c_void, len);
    if options_get_number((*wp).options, b"synchronize-panes\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
        window_pane_copy_paste(wp, buf, len);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_key(
    mut wp: *mut window_pane,
    mut c: *mut client,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut key: Key,
    mut m: *mut MouseEvent,
) -> i32 {
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    if key.is_mouse() && m.is_null() {
        return -1 as i32;
    }
    wme = (*wp).current_mode();
    if !wme.is_null() {
        if key.is_type(KeyType::MouseMove) {
            return 0 as i32;
        }
        if !c.is_null() {
            key = key.without_flags();
            window_mode_call(wme, |mode| mode.key(wme, c, s, wl, key, m));
        }
        return 0 as i32;
    }
    if window_pane_fd(wp).is_none()
        || (*wp)
            .flags
            .contains(PaneFlags::INPUTOFF)
    {
        return 0 as i32;
    }
    if input_key_pane(wp, key, m.as_ref()).is_err() {
        return -1 as i32;
    }
    if key.is_mouse() {
        return 0 as i32;
    }
    if options_get_number((*wp).options, b"synchronize-panes\0".as_ptr() as *const ::core::ffi::c_char) != 0 {
        window_pane_copy_key(wp, key);
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_is_visible(mut wp: *mut window_pane) -> i32 {
    let pane = &*wp;
    let window = &*pane.window();
    if !window.flags & WINDOW_ZOOMED != 0 {
        return 1 as i32;
    }
    return pane
        .layout_cell()
        .is_some() as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_exited(mut wp: *mut window_pane) -> i32 {
    return (window_pane_fd(wp).is_none()
        || (*wp)
            .flags
            .contains(PaneFlags::EXITED)) as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_search(
    mut wp: *mut window_pane,
    mut term: *const ::core::ffi::c_char,
    mut regex: i32,
    mut ignore: i32,
) -> u32 {
    let mut s: *mut Screen = &raw mut (*wp).base;
    let screen = &*s;
    let grid = &*screen.grid;
    let mut r: regex_t = regex_t {
        buffer: ptr::null_mut(),
        allocated: 0,
        used: 0,
        syntax: 0,
        fastmap: ptr::null_mut(),
        translate: ptr::null_mut(),
        re_nsub: 0,
        can_be_null_regs_allocated_fastmap_accurate_no_sub_not_bol_not_eol_newline_anchor: [0; 1],
        c2rust_padding: [0; 7],
    };
    let mut new: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut line: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut i: u32 = 0;
    let mut flags: i32 = 0 as i32;
    let mut found: i32 = 0;
    let mut n: usize = 0;
    if regex == 0 {
        if ignore != 0 {
            flags |= FNM_CASEFOLD;
        }
        xasprintf(&raw mut new, b"*%s*\0".as_ptr() as *const ::core::ffi::c_char, term);
    } else {
        if ignore != 0 {
            flags |= REG_ICASE;
        }
        if regcomp(&raw mut r, term, flags | REG_EXTENDED) != 0 as i32 {
            return 0 as u32;
        }
    }
    i = 0 as u32;
    while i < grid.height {
        line = grid_view_string_cells(screen.grid, 0 as u32, i, grid.width);
        n = strlen(line);
        while n > 0 as usize {
            if *(*__ctype_b_loc()).offset(*line.offset((n - 1) as isize) as u8 as i32 as isize) as i32
                & C2Rust_Unnamed::_ISspace.0 as i32 as u16 as i32
                == 0
            {
                break;
            }
            *line.offset((n - 1) as isize) = '\0' as ::core::ffi::c_char;
            n -= 1;
        }
        log_debug(
            b"%s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"window_pane_search\0".as_ptr() as *const ::core::ffi::c_char,
            line,
        );
        if regex == 0 {
            found = (fnmatch(new, line, flags) == 0 as i32) as i32;
        } else {
            found = (regexec(&raw mut r, line, 0 as usize, ptr::null_mut(), 0 as i32) == 0 as i32) as i32;
        }
        free(line as *mut ::core::ffi::c_void);
        if found != 0 {
            break;
        }
        i += 1;
    }
    if regex == 0 {
        free(new as *mut ::core::ffi::c_void);
    } else {
        regfree(&raw mut r);
    }
    if i == grid.height {
        return 0 as u32;
    }
    return i + 1;
}
unsafe extern "C" fn window_pane_choose_best(
    mut list: *mut *mut window_pane,
    mut size: u32,
) -> *mut window_pane {
    let mut next: *mut window_pane = ptr::null_mut();
    let mut best: *mut window_pane = ptr::null_mut();
    let mut i: u32 = 0;
    if size == 0 as u32 {
        return ptr::null_mut();
    }
    best = *list.offset(0isize);
    i = 1 as u32;
    while i < size {
        next = *list.offset(i as isize);
        if (*next).active_point > (*best).active_point {
            best = next;
        }
        i += 1;
    }
    return best;
}
unsafe extern "C" fn window_pane_full_size_offset(
    mut wp: *mut window_pane,
    mut xoff: *mut i32,
    mut yoff: *mut i32,
    mut sx: *mut u32,
    mut sy: *mut u32,
) {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let window = &*w;
    let mut sb_w: u32 = 0;
    if window_pane_scrollbar_reserve(wp) != 0 {
        sb_w = (pane
            .scrollbar_style
            .scrollbar_width()
            + pane
                .scrollbar_style
                .scrollbar_pad()) as u32;
    } else {
        sb_w = 0 as u32;
    }
    if window.sb_pos == PANE_SCROLLBARS_LEFT {
        *xoff = pane.xoff - sb_w as i32;
        *sx = pane.sx + sb_w;
    } else {
        *xoff = pane.xoff;
        *sx = pane.sx + sb_w;
    }
    *yoff = pane.yoff;
    *sy = pane.sy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_find_up(mut wp: *mut window_pane) -> *mut window_pane {
    let mut w: *mut window = ptr::null_mut();
    let mut next: *mut window_pane = ptr::null_mut();
    let mut best: *mut window_pane = ptr::null_mut();
    let mut list: *mut *mut window_pane = ptr::null_mut();
    let mut edge: i32 = 0;
    let mut left: i32 = 0;
    let mut right: i32 = 0;
    let mut end: i32 = 0;
    let mut status: i32 = 0;
    let mut found: i32 = 0;
    let mut xoff: i32 = 0;
    let mut yoff: i32 = 0;
    let mut size: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if wp.is_null() {
        return ptr::null_mut();
    }
    let pane = &*wp;
    w = pane.window();
    let window = &*w;
    status = window_get_pane_status(w);
    list = ptr::null_mut();
    size = 0 as u32;
    window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
    edge = yoff;
    if status == PANE_STATUS_TOP {
        if edge == 1 as i32 {
            edge = window.sy as i32 + 1 as i32;
        }
    } else if status == PANE_STATUS_BOTTOM {
        if edge == 0 as i32 {
            edge = window.sy as i32;
        }
    } else if edge == 0 as i32 {
        edge = window.sy as i32 + 1 as i32;
    }
    left = xoff;
    right = xoff + sx as i32;
    next = window_pane_first(w);
    while !next.is_null() {
        window_pane_full_size_offset(next, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
        if next != wp {
            if yoff + sy as i32 + 1 as i32 == edge {
                end = xoff + sx as i32 - 1 as i32;
                found = 0 as i32;
                if xoff < left && end > right {
                    found = 1 as i32;
                } else if xoff >= left && xoff <= right {
                    found = 1 as i32;
                } else if end >= left && end <= right {
                    found = 1 as i32;
                }
                if found != 0 {
                    list = xreallocarray(
                        list as *mut ::core::ffi::c_void,
                        (size + 1) as usize,
                        size_of::<*mut window_pane>(),
                    ) as *mut *mut window_pane;
                    let c2rust_fresh18 = size;
                    size += 1;
                    *list.offset(c2rust_fresh18 as isize) = next;
                }
            }
        }
        next = window_pane_next(w, next);
    }
    best = window_pane_choose_best(list, size);
    free(list as *mut ::core::ffi::c_void);
    return best;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_find_down(mut wp: *mut window_pane) -> *mut window_pane {
    let mut w: *mut window = ptr::null_mut();
    let mut next: *mut window_pane = ptr::null_mut();
    let mut best: *mut window_pane = ptr::null_mut();
    let mut list: *mut *mut window_pane = ptr::null_mut();
    let mut edge: i32 = 0;
    let mut left: i32 = 0;
    let mut right: i32 = 0;
    let mut end: i32 = 0;
    let mut status: i32 = 0;
    let mut found: i32 = 0;
    let mut xoff: i32 = 0;
    let mut yoff: i32 = 0;
    let mut size: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if wp.is_null() {
        return ptr::null_mut();
    }
    let pane = &*wp;
    w = pane.window();
    let window = &*w;
    status = window_get_pane_status(w);
    list = ptr::null_mut();
    size = 0 as u32;
    window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
    edge = yoff + sy as i32 + 1 as i32;
    if status == PANE_STATUS_TOP {
        if edge >= window.sy as i32 {
            edge = 1 as i32;
        }
    } else if status == PANE_STATUS_BOTTOM {
        if edge >= window.sy as i32 - 1 as i32 {
            edge = 0 as i32;
        }
    } else if edge >= window.sy as i32 {
        edge = 0 as i32;
    }
    left = pane.xoff;
    right = pane.xoff + pane.sx as i32;
    next = window_pane_first(w);
    while !next.is_null() {
        window_pane_full_size_offset(next, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
        if next != wp {
            if yoff == edge {
                end = xoff + sx as i32 - 1 as i32;
                found = 0 as i32;
                if xoff < left && end > right {
                    found = 1 as i32;
                } else if xoff >= left && xoff <= right {
                    found = 1 as i32;
                } else if end >= left && end <= right {
                    found = 1 as i32;
                }
                if found != 0 {
                    list = xreallocarray(
                        list as *mut ::core::ffi::c_void,
                        (size + 1) as usize,
                        size_of::<*mut window_pane>(),
                    ) as *mut *mut window_pane;
                    let c2rust_fresh19 = size;
                    size += 1;
                    *list.offset(c2rust_fresh19 as isize) = next;
                }
            }
        }
        next = window_pane_next(w, next);
    }
    best = window_pane_choose_best(list, size);
    free(list as *mut ::core::ffi::c_void);
    return best;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_find_left(mut wp: *mut window_pane) -> *mut window_pane {
    let mut w: *mut window = ptr::null_mut();
    let mut next: *mut window_pane = ptr::null_mut();
    let mut best: *mut window_pane = ptr::null_mut();
    let mut list: *mut *mut window_pane = ptr::null_mut();
    let mut edge: i32 = 0;
    let mut top: i32 = 0;
    let mut bottom: i32 = 0;
    let mut end: i32 = 0;
    let mut found: i32 = 0;
    let mut xoff: i32 = 0;
    let mut yoff: i32 = 0;
    let mut size: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if wp.is_null() {
        return ptr::null_mut();
    }
    let pane = &*wp;
    w = pane.window();
    let window = &*w;
    list = ptr::null_mut();
    size = 0 as u32;
    window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
    edge = xoff;
    if edge == 0 as i32 {
        edge = window.sx as i32 + 1 as i32;
    }
    top = yoff;
    bottom = yoff + sy as i32;
    next = window_pane_first(w);
    while !next.is_null() {
        window_pane_full_size_offset(next, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
        if next != wp {
            if xoff + sx as i32 + 1 as i32 == edge {
                end = yoff + sy as i32 - 1 as i32;
                found = 0 as i32;
                if yoff < top && end > bottom {
                    found = 1 as i32;
                } else if yoff >= top && yoff <= bottom {
                    found = 1 as i32;
                } else if end >= top && end <= bottom {
                    found = 1 as i32;
                }
                if found != 0 {
                    list = xreallocarray(
                        list as *mut ::core::ffi::c_void,
                        (size + 1) as usize,
                        size_of::<*mut window_pane>(),
                    ) as *mut *mut window_pane;
                    let c2rust_fresh20 = size;
                    size += 1;
                    *list.offset(c2rust_fresh20 as isize) = next;
                }
            }
        }
        next = window_pane_next(w, next);
    }
    best = window_pane_choose_best(list, size);
    free(list as *mut ::core::ffi::c_void);
    return best;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_find_right(mut wp: *mut window_pane) -> *mut window_pane {
    let mut w: *mut window = ptr::null_mut();
    let mut next: *mut window_pane = ptr::null_mut();
    let mut best: *mut window_pane = ptr::null_mut();
    let mut list: *mut *mut window_pane = ptr::null_mut();
    let mut edge: i32 = 0;
    let mut top: i32 = 0;
    let mut bottom: i32 = 0;
    let mut end: i32 = 0;
    let mut found: i32 = 0;
    let mut xoff: i32 = 0;
    let mut yoff: i32 = 0;
    let mut size: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if wp.is_null() {
        return ptr::null_mut();
    }
    let pane = &*wp;
    w = pane.window();
    let window = &*w;
    list = ptr::null_mut();
    size = 0 as u32;
    window_pane_full_size_offset(wp, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
    edge = xoff + sx as i32 + 1 as i32;
    if edge >= window.sx as i32 {
        edge = 0 as i32;
    }
    top = pane.yoff;
    bottom = pane.yoff + pane.sy as i32;
    next = window_pane_first(w);
    while !next.is_null() {
        window_pane_full_size_offset(next, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
        if next != wp {
            if xoff == edge {
                end = yoff + sy as i32 - 1 as i32;
                found = 0 as i32;
                if yoff < top && end > bottom {
                    found = 1 as i32;
                } else if yoff >= top && yoff <= bottom {
                    found = 1 as i32;
                } else if end >= top && end <= bottom {
                    found = 1 as i32;
                }
                if found != 0 {
                    list = xreallocarray(
                        list as *mut ::core::ffi::c_void,
                        (size + 1) as usize,
                        size_of::<*mut window_pane>(),
                    ) as *mut *mut window_pane;
                    let c2rust_fresh21 = size;
                    size += 1;
                    *list.offset(c2rust_fresh21 as isize) = next;
                }
            }
        }
        next = window_pane_next(w, next);
    }
    best = window_pane_choose_best(list, size);
    free(list as *mut ::core::ffi::c_void);
    return best;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_stack_push(mut stack: *mut Vec<PaneKey>, mut wp: *mut window_pane) {
    if !wp.is_null() {
        window_pane_stack_remove(stack, wp);
        (*stack).insert(0, (*wp).model_key());
        (*wp)
            .flags
            .insert(PaneFlags::VISITED);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_stack_remove(mut stack: *mut Vec<PaneKey>, mut wp: *mut window_pane) {
    if !wp.is_null()
        && (*wp)
            .flags
            .contains(PaneFlags::VISITED)
    {
        let key = (*wp).model_key();
        if (*stack).contains(&key) {
            (*stack).retain(|candidate| *candidate != key);
        } else {
            // A cross-window swap can change the pane's parent before clearing its old history link.
            let mut owner = windows_first();
            while !owner.is_null() {
                if (*owner)
                    .last_panes
                    .contains(&key)
                {
                    (*owner)
                        .last_panes
                        .retain(|candidate| *candidate != key);
                    break;
                }
                owner = windows_next(owner);
            }
        }
        (*wp)
            .flags
            .remove(PaneFlags::VISITED);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_clear_flags(mut wl: *mut winlink) {
    let mut r#loop: *mut winlink = ptr::null_mut();
    let winlink = &*wl;
    let window_pointer = winlink.window();
    let window = &mut *window_pointer;
    window.flags &= !WINDOW_ALERTFLAGS;
    r#loop = window_winlinks_first(window_pointer);
    while !r#loop.is_null() {
        let current_winlink = &mut *r#loop;
        if current_winlink.flags & WINLINK_ALERTFLAGS != 0 as i32 {
            current_winlink.flags &= !WINLINK_ALERTFLAGS;
            let session = current_winlink.session();
            server_status_session(session);
        }
        r#loop = window_winlinks_next(window_pointer, r#loop);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn winlink_shuffle_up(mut s: *mut session, mut wl: *mut winlink, mut before: i32) -> i32 {
    let mut idx: i32 = 0;
    let mut last: i32 = 0;
    if wl.is_null() {
        return -1 as i32;
    }
    if before != 0 {
        idx = (*wl).idx;
    } else {
        idx = (*wl).idx + 1 as i32;
    }
    last = idx;
    while last < INT_MAX {
        if winlink_find_by_index(&raw mut (*s).windows, last).is_null() {
            break;
        }
        last += 1;
    }
    if last == INT_MAX {
        return -1 as i32;
    }
    while last > idx {
        wl = winlink_find_by_index(&raw mut (*s).windows, last - 1 as i32);
        winlinks_remove(&raw mut (*s).windows, wl);
        (*wl).idx += 1;
        winlinks_insert(&raw mut (*s).windows, wl);
        last -= 1;
    }
    return idx;
}
unsafe fn window_pane_input_callback(
    core: crate::app::core::CoreHandle,
    mut c: *mut client,
    _path: *const ::core::ffi::c_char,
    mut error: i32,
    mut closed: i32,
    buffer: &[u8],
    cdata: *mut window_pane_input_data,
) -> usize {
    let mut wp: *mut window_pane = ptr::null_mut();
    let len = buffer.len();
    wp = window_pane_find_by_id(PaneId::new((*cdata).wp));
    if (*cdata)
        .file
        .is_some()
        && (wp.is_null() || (*c).flags & CLIENT_DEAD as u64 != 0)
    {
        if wp.is_null() {
            (*c).retval = 1 as i32;
            (*c).flags |= CLIENT_EXIT as u64;
        }
        file_cancel(
            core,
            (*cdata)
                .file
                .expect("pane input file key disappeared"),
        );
    } else if (*cdata)
        .file
        .is_none()
        || closed != 0
        || error != 0 as i32
    {
        cmdq_continue((*cdata).item);
        server_client_unref(c);
        drop(Box::from_raw(cdata));
    } else {
        input_parse_buffer(
            wp,
            buffer
                .as_ptr()
                .cast_mut(),
            len,
        );
    }
    len
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_start_input(
    mut wp: *mut window_pane,
    mut item: *mut cmdq_item,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> i32 {
    let mut c: *mut client = cmdq_get_client(item);
    let mut cdata: *mut window_pane_input_data = ptr::null_mut();
    if !(*wp)
        .flags
        .contains(PaneFlags::EMPTY)
    {
        *cause = xstrdup(b"pane is not empty\0".as_ptr() as *const ::core::ffi::c_char);
        return -1 as i32;
    }
    if (*c).flags & (CLIENT_DEAD | CLIENT_EXITED) as u64 != 0 {
        return 1 as i32;
    }
    if !(*c)
        .session
        .is_null()
    {
        return 1 as i32;
    }
    cdata = Box::into_raw(Box::new(window_pane_input_data {
        item,
        wp: (*wp)
            .id
            .get(),
        file: None,
    }));
    let core = (*c)
        .core_handle
        .expect("pane input client missing core handle");
    (*cdata).file = file_read(
        core,
        c,
        b"-\0".as_ptr() as *const ::core::ffi::c_char,
        Some(Box::new(move |core, c, path, error, closed, buffer| {
            window_pane_input_callback(core, c, path, error, closed, buffer, cdata)
        })),
    );
    (*c).references += 1;
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_new_data(
    mut wp: *mut window_pane,
    mut wpo: *mut window_pane_offset,
    mut size: *mut usize,
) -> *mut ::core::ffi::c_void {
    let Some(endpoint) = window_pane_endpoint(wp) else {
        *size = 0;
        return ptr::null_mut();
    };
    let len = endpoint
        .ingress
        .len();
    // A long-running pane can wrap its byte offsets; clamp a lagging cursor to retained input.
    let used = (*wpo)
        .used
        .wrapping_sub((*wp).base_offset)
        .min(len);
    *size = len - used;
    return endpoint
        .ingress
        .as_mut_ptr()
        .add(used) as *mut ::core::ffi::c_void;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_update_used_data(
    mut wp: *mut window_pane,
    mut wpo: *mut window_pane_offset,
    mut size: usize,
) {
    // A long-running pane can wrap its byte offsets; retain the C counter arithmetic.
    let used = (*wpo)
        .used
        .wrapping_sub((*wp).base_offset);
    let input_len = window_pane_input_len(wp);
    let available = input_len.wrapping_sub(used);
    if size > available {
        size = available;
    }
    (*wpo).used = (*wpo)
        .used
        .wrapping_add(size);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_default_cursor(mut wp: *mut window_pane) {
    screen_set_default_cursor((*wp).screen, (*wp).options);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_mode(mut wp: *mut window_pane) -> i32 {
    let pane = &*wp;
    let mode = pane.current_mode();
    if !mode.is_null() {
        if ptr::eq((*mode).mode, &window_copy_mode) {
            return WINDOW_PANE_COPY_MODE;
        }
        if ptr::eq((*mode).mode, &window_view_mode) {
            return WINDOW_PANE_VIEW_MODE;
        }
    }
    return WINDOW_PANE_NO_MODE;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_show_scrollbar(mut wp: *mut window_pane) -> i32 {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let window = &*w;
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    if (*wp)
        .base
        .saved_grid
        .is_some()
    {
        return 0 as i32;
    }
    let active_pointer = window.active();
    if window.flags & WINDOW_ZOOMED != 0 && !active_pointer.is_null() {
        let active_pane = &*active_pointer;
        wme = active_pane.current_mode();
        if !wme.is_null()
            && (*wme)
                .mode
                .flags
                & WINDOW_MODE_HIDE_SCROLLBARS
                != 0
        {
            return 0 as i32;
        }
    }
    if window.sb == PANE_SCROLLBARS_ALWAYS
        || window.sb == PANE_SCROLLBARS_AUTOHIDE
        || window.sb == PANE_SCROLLBARS_MODAL && window_pane_mode(wp) != WINDOW_PANE_NO_MODE
    {
        return 1 as i32;
    }
    return 0 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_reserve(mut wp: *mut window_pane) -> i32 {
    if window_pane_show_scrollbar(wp) == 0 {
        return 0 as i32;
    }
    let pane = &*wp;
    let window = &*pane.window();
    return (window.sb == PANE_SCROLLBARS_ALWAYS) as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_overlay(mut wp: *mut window_pane) -> i32 {
    if window_pane_show_scrollbar(wp) == 0 {
        return 0 as i32;
    }
    return window_pane_scrollbar_auto_hide(wp);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_visible(mut wp: *mut window_pane) -> i32 {
    if window_pane_show_scrollbar(wp) == 0 {
        return 0 as i32;
    }
    if window_pane_scrollbar_auto_hide(wp) == 0 {
        return 1 as i32;
    }
    return (*wp).sb_auto_visible;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_start_timer(mut wp: *mut window_pane) {
    if window_pane_scrollbar_auto_hide(wp) == 0 || (*wp).sb_auto_visible == 0 {
        return;
    }
    let pane = &*wp;
    let window = &*pane.window();
    let delay =
        options_get_number(window.options, b"pane-scrollbars-timeout\0".as_ptr() as *const ::core::ffi::c_char)
            as u32;
    let model = pane
        .model
        .expect("registered pane has no model handle");
    let key = pane
        .key
        .expect("registered pane has no model key");
    let order = pane
        .scrollbar_deadline_order
        .expect("registered pane has no scrollbar deadline order");
    model
        .try_arm(
            DeadlineOwner::Pane(key),
            DeadlineKind::PaneScrollbar,
            order,
            tokio::time::Instant::now() + std::time::Duration::from_millis(u64::from(delay)),
        )
        .unwrap_or_else(|_| {
            fatalx(
                b"out of memory\0"
                    .as_ptr()
                    .cast(),
            )
        });
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_scrollbar_show(mut wp: *mut window_pane, mut start_timer: i32) {
    let mut changed: i32 = 0 as i32;
    if window_pane_scrollbar_auto_hide(wp) == 0 {
        return;
    }
    if window_pane_show_scrollbar(wp) == 0 {
        return;
    }
    if (*wp).sb_auto_visible == 0 {
        (*wp).sb_auto_visible = 1 as i32;
        changed = 1 as i32;
    }
    let model = (*wp)
        .model
        .expect("registered pane has no model handle");
    let key = (*wp)
        .key
        .expect("registered pane has no model key");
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
    let model = (*wp)
        .model
        .expect("registered pane has no model handle");
    let key = (*wp)
        .key
        .expect("registered pane has no model key");
    model.disarm(DeadlineOwner::Pane(key), DeadlineKind::PaneScrollbar);
    (*wp).sb_auto_hover = 0 as i32;
    if (*wp).sb_auto_visible == 0 {
        return;
    }
    (*wp).sb_auto_visible = 0 as i32;
    window_pane_scrollbar_redraw_visibility(wp);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_bg(mut wp: *mut window_pane) -> i32 {
    let mut c: i32 = 0;
    let mut defaults: Cell = Cell::default();
    c = window_pane_get_bg_control_client(wp);
    if c == -1 as i32 {
        tty_default_colours(&raw mut defaults, wp, ptr::null_mut());
        if defaults
            .background
            .is_default_or_terminal()
        {
            c = window_get_bg_client(wp);
        } else {
            c = defaults
                .background
                .into();
        }
    }
    return c;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_get_bg_client(mut wp: *mut window_pane) -> i32 {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let mut r#loop: *mut client = ptr::null_mut();
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        if (*r#loop).flags & CLIENT_UNATTACHEDFLAGS as u64 == 0 {
            if !((*r#loop)
                .session
                .is_null()
                || session_has((*r#loop).session, w) == 0)
            {
                if let Some(bg) = (*r#loop)
                    .tty
                    .bg
                {
                    return bg.into();
                }
            }
        }
        r#loop = (*r#loop)
            .entry
            .tqe_next;
    }
    return -1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_bg_control_client(mut wp: *mut window_pane) -> i32 {
    let mut c: *mut client = ptr::null_mut();
    let Some(control_bg) = (*wp).control_bg else {
        return -1 as i32;
    };
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).flags & CLIENT_CONTROL as u64 != 0 {
            return control_bg.into();
        }
        c = (*c)
            .entry
            .tqe_next;
    }
    return -1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_fg(mut wp: *mut window_pane) -> i32 {
    let pane = &*wp;
    let mut w: *mut window = pane.window();
    let mut r#loop: *mut client = ptr::null_mut();
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        if (*r#loop).flags & CLIENT_UNATTACHEDFLAGS as u64 == 0 {
            if !((*r#loop)
                .session
                .is_null()
                || session_has((*r#loop).session, w) == 0)
            {
                if let Some(fg) = (*r#loop)
                    .tty
                    .fg
                {
                    return fg.into();
                }
            }
        }
        r#loop = (*r#loop)
            .entry
            .tqe_next;
    }
    return -1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_fg_control_client(mut wp: *mut window_pane) -> i32 {
    let mut c: *mut client = ptr::null_mut();
    let Some(control_fg) = (*wp).control_fg else {
        return -1 as i32;
    };
    c = server_clients.tqh_first;
    while !c.is_null() {
        if (*c).flags & CLIENT_CONTROL as u64 != 0 {
            return control_fg.into();
        }
        c = (*c)
            .entry
            .tqe_next;
    }
    return -1 as i32;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_theme(mut wp: *mut window_pane) -> client_theme {
    let mut w: *mut window = ptr::null_mut();
    let mut r#loop: *mut client = ptr::null_mut();
    let mut found_light: i32 = 0 as i32;
    let mut found_dark: i32 = 0 as i32;
    if wp.is_null() {
        return client_theme::THEME_UNKNOWN;
    }
    let pane = &*wp;
    w = pane.window();
    r#loop = server_clients.tqh_first;
    while !r#loop.is_null() {
        if (*r#loop).flags & CLIENT_UNATTACHEDFLAGS as u64 == 0 {
            if !((*r#loop)
                .session
                .is_null()
                || session_has((*r#loop).session, w) == 0)
            {
                match (*r#loop).theme {
                    client_theme::THEME_LIGHT => {
                        found_light = 1 as i32;
                    }
                    client_theme::THEME_DARK => {
                        found_dark = 1 as i32;
                    }
                    client_theme::THEME_UNKNOWN | _ => {}
                }
            }
        }
        r#loop = (*r#loop)
            .entry
            .tqe_next;
    }
    if found_dark != 0 && found_light == 0 {
        return client_theme::THEME_DARK;
    }
    if found_light != 0 && found_dark == 0 {
        return client_theme::THEME_LIGHT;
    }
    Colour::try_from(window_pane_get_bg(wp)).map_or(client_theme::THEME_UNKNOWN, Colour::background_theme)
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_send_theme_update(mut wp: *mut window_pane) {
    let mut theme: client_theme = client_theme::THEME_UNKNOWN;
    if wp.is_null() || window_pane_exited(wp) != 0 {
        return;
    }
    if !(*wp)
        .flags
        .contains(PaneFlags::THEMECHANGED)
    {
        return;
    }
    let pane = &*wp;
    let screen = &*pane.screen;
    if !screen
        .mode
        .contains(ScreenMode::THEME_UPDATES)
    {
        return;
    }
    theme = window_pane_get_theme(wp);
    if theme.0
        == (*wp)
            .last_theme
            .0
    {
        return;
    }
    (*wp).last_theme = theme;
    (*wp)
        .flags
        .remove(PaneFlags::THEMECHANGED);
    match theme {
        client_theme::THEME_LIGHT => {
            log_debug(
                b"%s: %%%u light theme\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_send_theme_update\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp)
                    .id
                    .get(),
            );
            window_pane_write(wp, b"\x1B[?997;2n");
        }
        client_theme::THEME_DARK => {
            log_debug(
                b"%s: %%%u dark theme\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_send_theme_update\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp)
                    .id
                    .get(),
            );
            window_pane_write(wp, b"\x1B[?997;1n");
        }
        client_theme::THEME_UNKNOWN => {
            log_debug(
                b"%s: %%%u unknown theme\0".as_ptr() as *const ::core::ffi::c_char,
                b"window_pane_send_theme_update\0".as_ptr() as *const ::core::ffi::c_char,
                (*wp)
                    .id
                    .get(),
            );
        }
        _ => {}
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_status_get_range(
    mut wp: *mut window_pane,
    mut x: u32,
    mut y: u32,
) -> *mut style_range {
    let mut srs: *mut style_ranges = ptr::null_mut();
    let mut line: u32 = 0;
    let mut pane_status: i32 = 0;
    if wp.is_null() {
        return ptr::null_mut();
    }
    srs = &raw mut (*wp)
        .border_status_line
        .ranges;
    pane_status = window_pane_get_pane_status(wp);
    if pane_status == PANE_STATUS_TOP {
        line = ((*wp).yoff - 1 as i32) as u32;
    } else if pane_status == PANE_STATUS_BOTTOM {
        line = ((*wp).yoff + (*wp).sy as i32) as u32;
    }
    if pane_status == PANE_STATUS_OFF || line != y {
        return ptr::null_mut();
    }
    // The first two border columns precede the stored range coordinates.
    return style_ranges_get_range(
        srs,
        x.wrapping_sub((*wp).xoff as u32)
            .wrapping_sub(2),
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_get_pane_lines(mut w: *mut window) -> pane_lines {
    let mut oo: *mut OptionStore = ptr::null_mut();
    oo = (*w).options;
    return pane_lines(
        options_get_number(oo, b"pane-border-lines\0".as_ptr() as *const ::core::ffi::c_char) as u32
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_pane_lines(mut wp: *mut window_pane) -> pane_lines {
    let mut oo: *mut OptionStore = ptr::null_mut();
    if window_pane_is_floating(wp) == 0 {
        let pane = &*wp;
        let window = &*pane.window();
        oo = window.options;
    } else {
        oo = (*wp).options;
    }
    return pane_lines(
        options_get_number(oo, b"pane-border-lines\0".as_ptr() as *const ::core::ffi::c_char) as u32
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_get_pane_status(mut w: *mut window) -> i32 {
    let mut status: i32 = 0;
    status =
        options_get_number((*w).options, b"pane-border-status\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    if status == PANE_STATUS_TOP_FLOATING || status == PANE_STATUS_BOTTOM_FLOATING {
        return PANE_STATUS_OFF;
    }
    return status;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_get_pane_status(mut wp: *mut window_pane) -> i32 {
    let mut wme: *mut window_mode_entry = ptr::null_mut();
    let mut status: i32 = 0;
    let pane = &*wp;
    wme = pane.current_mode();
    if !wme.is_null()
        && (*wme)
            .mode
            .flags
            & WINDOW_MODE_HIDE_PANE_STATUS
            != 0
        && (*wp)
            .flags
            .contains(PaneFlags::ZOOMED)
    {
        return PANE_STATUS_OFF;
    }
    if window_pane_is_floating(wp) == 0 {
        return window_get_pane_status(pane.window());
    }
    if window_pane_get_pane_lines(wp).0 == pane_lines::PANE_LINES_NONE.0 {
        return PANE_STATUS_OFF;
    }
    status =
        options_get_number((*wp).options, b"pane-border-status\0".as_ptr() as *const ::core::ffi::c_char) as i32;
    if status == PANE_STATUS_TOP_FLOATING {
        return PANE_STATUS_TOP;
    }
    if status == PANE_STATUS_BOTTOM_FLOATING {
        return PANE_STATUS_BOTTOM;
    }
    return status;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn window_pane_is_floating(mut wp: *mut window_pane) -> i32 {
    let pane = &*wp;
    let Some(cell) = pane.layout_cell() else {
        return 0;
    };
    let window = &*pane.window();
    window
        .layout
        .is_floating(cell) as i32
}
