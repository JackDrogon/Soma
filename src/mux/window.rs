use std::ffi::{CStr, CString, c_char, c_void};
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
use crate::config::options::{OptionParent, options_create, options_free};
use crate::mux::alerts::alerts_queue;
use crate::mux::layout::{layout_assign_pane, layout_fix_panes, layout_floating_pane, layout_free, layout_init};
use crate::mux::model::{ClientFileKey, LayoutNodeKey, ModelHandle, PaneKey, SessionKey, WinLinkKey, WindowKey};
pub use crate::mux::session::session;
use crate::mux::session::session_has;
use crate::mux::spawn::{
    OwnedRespawnRequest, cancel_respawn_request, commit_respawn_request, spawn_editor_finish,
};
use crate::mux::{PaneId, WindowId};
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::compat::strtonum::strtonum_bytes;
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
use crate::events::payload::{event_payload_create, event_payload_set_target};
use crate::events::{events_fire, events_fire_pane, events_fire_window};

use crate::app::log::LogBytes;
use crate::app::server::{server_check_marked, server_clear_marked};
use crate::app::tmux::{clean_name_bytes, global_options};
use crate::command::cmd_queue::cmdq_continue;
use crate::platform::xmalloc::{xmalloc, xstrdup};
use crate::terminal::colour::{AnsiColour, Colour, ColourPalette};
use crate::terminal::grid_view::grid_view_string_cells;
use crate::ui::prompt::prompt_type_string;
use crate::ui::window_copy::{window_copy_mode, window_view_mode};

fn allocate_owner_deadline_order(model: ModelHandle) -> DeadlineDispatchOrder {
    // SAFETY: a model handle is only used while its owning core is live on the role thread.
    unsafe {
        model
            .allocate_deadline_order()
            .unwrap_or_else(|_| crate::fatalx!("out of memory"))
    }
}

macro_rules! c_string_slice {
    ($value:expr) => {
        CStr::from_ptr($value).to_bytes()
    };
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
                .with_registry(|registry| match registry.window(key) {
                    Some(window) => ptr::from_ref(window).cast_mut(),
                    None => ptr::null_mut(),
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
                .with_registry(|registry| match registry.session(key) {
                    Some(session) => ptr::from_ref(session).cast_mut(),
                    None => ptr::null_mut(),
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
    pub(crate) alerts_queued: bool,
    pub options: *mut OptionStore,
    pub winlinks: Vec<WinLinkKey>,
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
            model.with_registry(|registry| match registry.pane(key) {
                Some(pane) => ptr::from_ref(pane).cast_mut(),
                None => ptr::null_mut(),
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

fn window_list_pane(window: &window, key: Option<PaneKey>) -> *mut window_pane {
    let Some(key) = key else {
        return ptr::null_mut();
    };
    if !window
        .panes
        .contains(&key)
    {
        return ptr::null_mut();
    }
    window.selected_pane(Some(key))
}

fn window_list_neighbor(
    window: &window,
    order: &[PaneKey],
    pane: &window_pane,
    forward: bool,
) -> *mut window_pane {
    let key = pane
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
    let window = &*window;
    window_list_pane(
        window,
        window
            .panes
            .first()
            .copied(),
    )
}

/// Returns the last pane in index order.
#[inline]
pub unsafe fn window_pane_last(window: *mut window) -> *mut window_pane {
    let window = &*window;
    window_list_pane(
        window,
        window
            .panes
            .last()
            .copied(),
    )
}

/// Returns the next pane in index order before a callback changes membership.
#[inline]
pub unsafe fn window_pane_next(window: *mut window, pane: *mut window_pane) -> *mut window_pane {
    let window = &*window;
    window_list_neighbor(window, &window.panes, &*pane, true)
}

/// Returns the preceding pane in index order.
#[inline]
pub unsafe fn window_pane_previous(window: *mut window, pane: *mut window_pane) -> *mut window_pane {
    let window = &*window;
    window_list_neighbor(window, &window.panes, &*pane, false)
}

/// Returns the first pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_zfirst(window: *mut window) -> *mut window_pane {
    let window = &*window;
    window_list_pane(
        window,
        window
            .z_order
            .first()
            .copied(),
    )
}

/// Returns the last pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_zlast(window: *mut window) -> *mut window_pane {
    let window = &*window;
    window_list_pane(
        window,
        window
            .z_order
            .last()
            .copied(),
    )
}

/// Returns the next pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_znext(window: *mut window, pane: *mut window_pane) -> *mut window_pane {
    let window = &*window;
    window_list_neighbor(window, &window.z_order, &*pane, true)
}

/// Returns the preceding pane in front-to-back z order.
#[inline]
pub unsafe fn window_pane_zprevious(window: *mut window, pane: *mut window_pane) -> *mut window_pane {
    let window = &*window;
    window_list_neighbor(window, &window.z_order, &*pane, false)
}

/// Repositions an existing pane in the front-to-back order after removing it.
pub unsafe fn window_pane_z_move(window: *mut window, pane: *mut window_pane, index: usize) {
    let pane = &*pane;
    let window = &mut *window;
    let key = pane.model_key();
    let order = &mut window.z_order;
    let old_index = order
        .iter()
        .position(|candidate| *candidate == key)
        .expect("pane not in z order");
    order.remove(old_index);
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
    let window = &*window;
    window_list_pane(
        window,
        window
            .last_panes
            .first()
            .copied(),
    )
}

/// Returns the next pane in the selection history.
#[inline]
pub unsafe fn window_pane_last_next(window: *mut window, pane: *mut window_pane) -> *mut window_pane {
    let window = &*window;
    window_list_neighbor(window, &window.last_panes, &*pane, true)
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
            model.with_registry(|registry| match registry.window_storage(key) {
                Some(window) => ptr::from_ref(window).cast_mut(),
                None => ptr::null_mut(),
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
        match self
            .modes
            .first()
        {
            Some(&mode) => mode,
            None => ptr::null_mut(),
        }
    }

    /// Borrows the pane-owned prompt for the existing drawing and key APIs.
    #[inline]
    pub fn prompt_ptr(&mut self) -> *mut prompt {
        match self
            .prompt
            .as_deref_mut()
        {
            Some(prompt) => prompt,
            None => ptr::null_mut(),
        }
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
    unsafe fn from_owner(pane: *mut window_pane) -> Self {
        Self {
            pane: (*pane)
                .endpoint
                .get(),
            pipe: (*pane)
                .pipe_endpoint
                .get(),
            started: false,
            failure_reported: false,
        }
    }

    unsafe fn pipe_from_owner(pane: *mut window_pane) -> Self {
        Self {
            pane: ptr::null_mut(),
            pipe: (*pane)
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
    unsafe fn close_set(&self, pane: *mut window_pane) -> PaneCloseSet {
        match self {
            Self::PipeClose | Self::PipeCommand(_) => PaneCloseSet::pipe_from_owner(pane),
            Self::ServerDestroy {
                ..
            }
            | Self::FinalFree
            | Self::Respawn(_) => PaneCloseSet::from_owner(pane),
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

unsafe fn window_pending_lifecycle(window: *mut window) -> Option<&'static mut WindowPendingLifecycle> {
    (*window)
        .pending_lifecycle
        .cast::<WindowPendingLifecycle>()
        .as_mut()
}

unsafe fn window_clear_pending_lifecycle(window: *mut window) {
    let pending = (*window).pending_lifecycle;
    (*window).pending_lifecycle = ptr::null_mut();
    if !pending.is_null() {
        drop(Box::from_raw(pending.cast::<WindowPendingLifecycle>()));
        window_remove_ref(window, c"window lifecycle".as_ptr());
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
    model: ModelHandle,
    pane: PaneKey,
    pub(crate) instance: Option<crate::runtime::deadline::ModeInstance>,
    source_pane: Option<PaneKey>,
    pub mode: &'static WindowModeDescriptor,
    pub state: Option<Box<dyn WindowMode>>,
    removed: bool,
    dispatch_depth: usize,
    pub screen: *mut Screen,
    pub prefix: u32,
    pub kill: i32,
}

pub(crate) fn resolve_mode_pane(model: ModelHandle, key: Option<PaneKey>) -> *mut window_pane {
    let Some(key) = key else {
        return ptr::null_mut();
    };
    // SAFETY: mode state only resolves panes on the server role thread while the core is live;
    // the lookup does not re-enter the registry and the reference does not escape the closure.
    unsafe {
        model.with_registry(|registry| {
            registry
                .pane(key)
                .map_or(ptr::null_mut(), |pane| ptr::from_ref(pane).cast_mut())
        })
    }
}

impl window_mode_entry {
    fn lookup_pane(&self, key: Option<PaneKey>) -> *mut window_pane {
        resolve_mode_pane(self.model, key)
    }

    /// Returns the pane that owns this mode entry.
    #[inline]
    pub fn pane(&self) -> *mut window_pane {
        self.lookup_pane(Some(self.pane))
    }

    /// Returns the copy-mode source pane, or null after it is removed.
    #[inline]
    pub fn source_pane(&self) -> *mut window_pane {
        self.lookup_pane(self.source_pane)
    }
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

fn new_mode_entry(
    pane: &window_pane,
    source_pane: Option<&window_pane>,
    descriptor: &'static WindowModeDescriptor,
) -> *mut window_mode_entry {
    let source_pane = source_pane.map(window_pane::model_key);
    Box::into_raw(Box::new(window_mode_entry {
        model: pane
            .model
            .expect("mode pane must have a core owner"),
        pane: pane.model_key(),
        instance: None,
        source_pane,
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
    pub entry: WindowPaneResizeLink,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct WindowPaneResizeLink {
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
pub unsafe fn winlinks_empty(winlinks: *mut winlinks) -> i32 {
    (*winlinks).is_empty() as i32
}

pub unsafe fn winlinks_move(destination: *mut winlinks, source: *mut winlinks) {
    *destination = mem::take(&mut *source);
}

/// Resolve a link without extending a registry borrow across callbacks.
pub(crate) unsafe fn winlink_pointer(model: ModelHandle, key: WinLinkKey) -> *mut winlink {
    model.with_registry(|registry| match registry.winlink(key) {
        Some(winlink) => ptr::from_ref(winlink).cast_mut(),
        None => ptr::null_mut(),
    })
}

// Ordinary link maps are embedded in sessions. Detached maps in group/renumber
// operations use the explicit-model traversal variants below instead.
unsafe fn winlinks_session(winlinks: *mut winlinks) -> *mut session {
    winlinks
        .cast::<u8>()
        .sub(mem::offset_of!(session, windows))
        .cast::<session>()
}

unsafe fn winlinks_model(winlinks: *mut winlinks) -> ModelHandle {
    let session = &*winlinks_session(winlinks);
    session
        .model
        .expect("registered session must have a model")
}

pub(crate) unsafe fn winlinks_first_in(winlinks: *mut winlinks, model: ModelHandle) -> *mut winlink {
    match (*winlinks)
        .values()
        .next()
    {
        Some(&key) => winlink_pointer(model, key),
        None => ptr::null_mut(),
    }
}

pub(crate) unsafe fn winlinks_next_in(winlinks: *mut winlinks, link: *mut winlink) -> *mut winlink {
    let link = &*link;
    let next = (*winlinks)
        .range((Bound::Excluded(link.idx), Bound::Unbounded))
        .next();
    match next {
        Some((_, &key)) => winlink_pointer(link.model, key),
        None => ptr::null_mut(),
    }
}

pub unsafe fn windows_clear() {
    (*(&raw mut WINDOWS)).clear();
}

pub unsafe fn all_window_panes_clear() {
    (*(&raw mut ALL_WINDOW_PANES)).clear();
}

static mut next_window_pane_id: u32 = 0;
static mut next_window_id: u32 = 0;
static mut next_active_point: u32 = 0;
pub unsafe fn windows_remove(window: *mut window) -> *mut window {
    let _ = (*(&raw mut WINDOWS)).remove(&(*window).id);
    window
}
pub unsafe fn windows_first() -> *mut window {
    match (*(&raw mut WINDOWS))
        .values()
        .next()
    {
        Some(&window) => window,
        None => ptr::null_mut(),
    }
}
pub unsafe fn windows_next(window: *mut window) -> *mut window {
    let next = (*(&raw mut WINDOWS))
        .range((Bound::Excluded((*window).id), Bound::Unbounded))
        .next();
    match next {
        Some((_, &window)) => window,
        None => ptr::null_mut(),
    }
}
pub unsafe fn windows_find(window: *mut window) -> *mut window {
    match (*(&raw mut WINDOWS)).get(&(*window).id) {
        Some(&window) => window,
        None => ptr::null_mut(),
    }
}
pub unsafe fn windows_insert(window: *mut window) -> *mut window {
    match (*(&raw mut WINDOWS)).entry((*window).id) {
        std::collections::btree_map::Entry::Occupied(occupied) => *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(window);
            ptr::null_mut()
        }
    }
}
pub unsafe fn winlinks_next(link: *mut winlink) -> *mut winlink {
    let winlink = &*link;
    let session = &mut *winlink.session();
    winlinks_next_in(&raw mut session.windows, link)
}
pub unsafe fn winlinks_prev(link: *mut winlink) -> *mut winlink {
    let winlink = &*link;
    let session = &mut *winlink.session();
    let winlinks = &raw mut session.windows;
    let previous = (*winlinks)
        .range(..winlink.idx)
        .next_back();
    match previous {
        Some((_, &key)) => winlink_pointer(winlink.model, key),
        None => ptr::null_mut(),
    }
}
pub unsafe fn winlinks_first(winlinks: *mut winlinks) -> *mut winlink {
    if (*winlinks).is_empty() {
        return ptr::null_mut();
    }
    winlinks_first_in(winlinks, winlinks_model(winlinks))
}
pub unsafe fn winlinks_last(winlinks: *mut winlinks) -> *mut winlink {
    if (*winlinks).is_empty() {
        return ptr::null_mut();
    }
    let model = winlinks_model(winlinks);
    match (*winlinks)
        .values()
        .next_back()
    {
        Some(&key) => winlink_pointer(model, key),
        None => ptr::null_mut(),
    }
}
pub unsafe fn winlinks_remove(winlinks: *mut winlinks, link: *mut winlink) -> *mut winlink {
    (*winlinks).remove(&(*link).idx);
    link
}
pub unsafe fn winlinks_find(winlinks: *mut winlinks, link: *mut winlink) -> *mut winlink {
    let link = &*link;
    match (*winlinks).get(&link.idx) {
        Some(&key) => winlink_pointer(link.model, key),
        None => ptr::null_mut(),
    }
}
pub unsafe fn winlinks_insert(winlinks: *mut winlinks, link: *mut winlink) -> *mut winlink {
    let link = &*link;
    match (*winlinks).entry(link.idx) {
        std::collections::btree_map::Entry::Occupied(occupied) => winlink_pointer(link.model, *occupied.get()),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(
                link.key
                    .expect("registered winlink must have a key"),
            );
            ptr::null_mut()
        }
    }
}
pub unsafe fn window_pane_tree_remove(pane: *mut window_pane) -> *mut window_pane {
    let _ = (*(&raw mut ALL_WINDOW_PANES)).remove(&(*pane).id);
    pane
}
pub unsafe fn window_pane_tree_insert(pane: *mut window_pane) -> *mut window_pane {
    match (*(&raw mut ALL_WINDOW_PANES)).entry((*pane).id) {
        std::collections::btree_map::Entry::Occupied(occupied) => *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(pane);
            ptr::null_mut()
        }
    }
}
pub unsafe fn window_pane_tree_find(pane: *mut window_pane) -> *mut window_pane {
    match (*(&raw mut ALL_WINDOW_PANES)).get(&(*pane).id) {
        Some(&pane) => pane,
        None => ptr::null_mut(),
    }
}
pub unsafe fn window_pane_tree_first() -> *mut window_pane {
    match (*(&raw mut ALL_WINDOW_PANES))
        .values()
        .next()
    {
        Some(&pane) => pane,
        None => ptr::null_mut(),
    }
}
pub unsafe fn window_pane_tree_next(pane: *mut window_pane) -> *mut window_pane {
    let next = (*(&raw mut ALL_WINDOW_PANES))
        .range((Bound::Excluded((*pane).id), Bound::Unbounded))
        .next();
    match next {
        Some((_, &pane)) => pane,
        None => ptr::null_mut(),
    }
}
pub unsafe fn window_cmp(first: *mut window, second: *mut window) -> i32 {
    // Window ids are a wrapping u32 sequence in the C model.
    (*first)
        .id
        .get()
        .wrapping_sub(
            (*second)
                .id
                .get(),
        ) as i32
}
unsafe fn window_fire_renamed(window: *mut window, old_name: *const c_char) {
    let mut target = cmd_find_state::default();
    let payload_pointer = event_payload_create();
    cmd_find_from_window(&mut target, window, FindFlags::empty());
    event_payload_set_target(payload_pointer, &target);
    // SAFETY: the payload is newly created and remains exclusively owned until events_fire consumes it.
    let payload = &mut *payload_pointer;
    payload.set_window(b"window", &*window);
    payload.set(b"old_name", c_string_slice!(old_name));
    payload.set(b"new_name", c_string_slice!((*window).name));
    events_fire(c"window-renamed".as_ptr(), payload_pointer);
}
unsafe fn window_fire_pane_changed(window: *mut window, pane: *mut window_pane, last_pane: *mut window_pane) {
    let mut target = cmd_find_state::default();
    let payload_pointer = event_payload_create();
    cmd_find_from_pane(&mut target, pane, FindFlags::empty());
    event_payload_set_target(payload_pointer, &target);
    // SAFETY: the payload is newly created and remains exclusively owned until events_fire consumes it.
    let payload = &mut *payload_pointer;
    payload.set_window(b"window", &*window);
    payload.set_pane(b"pane", &mut *pane);
    payload.set_pane(b"new_pane", &mut *pane);
    if !last_pane.is_null() {
        payload.set_pane(b"old_pane", &mut *last_pane);
    }
    events_fire(c"window-pane-changed".as_ptr(), payload_pointer);
}
pub unsafe fn window_fire_pane_moved(
    pane: *mut window_pane,
    old_window: *mut window,
    old_index: i32,
    new_window: *mut window,
    new_index: i32,
) {
    let mut target = cmd_find_state::default();
    let payload_pointer = event_payload_create();
    cmd_find_from_pane(&mut target, pane, FindFlags::empty());
    event_payload_set_target(payload_pointer, &target);
    // SAFETY: the payload is newly created and remains exclusively owned until events_fire consumes it.
    let payload = &mut *payload_pointer;
    payload.set_pane(b"pane", &mut *pane);
    payload.set_window(b"window", &*new_window);
    payload.set_window(b"old_window", &*old_window);
    payload.set_window(b"new_window", &*new_window);
    if old_index != -1 {
        payload.set_int(b"old_window_index", old_index);
    }
    if new_index != -1 {
        payload.set_int(b"window_index", new_index);
        payload.set_int(b"new_window_index", new_index);
    }
    events_fire(c"pane-moved".as_ptr(), payload_pointer);
}
unsafe fn window_fire_pane_mode_changed(
    name: *const c_char,
    pane: *mut window_pane,
    previous: *const c_char,
    current: *const c_char,
    entered: i32,
) {
    let mut target = cmd_find_state::default();
    let payload_pointer = event_payload_create();
    cmd_find_from_pane(&mut target, pane, FindFlags::empty());
    event_payload_set_target(payload_pointer, &target);
    // SAFETY: the payload is newly created and remains exclusively owned until events_fire consumes it.
    let payload = &mut *payload_pointer;
    payload.set_pane(b"pane", &mut *pane);
    let pane = &*pane;
    payload.set_window(b"window", &*pane.window());
    if !current.is_null() {
        payload.set(b"current_mode", c_string_slice!(current));
    }
    if !previous.is_null() {
        payload.set(b"previous_mode", c_string_slice!(previous));
    }
    payload.set_int(b"mode_entered", entered);
    events_fire(name, payload_pointer);
}
unsafe fn window_fire_pane_prompt(name: *const c_char, pane: *mut window_pane, kind: prompt_type) {
    let mut target = cmd_find_state::default();
    let payload_pointer = event_payload_create();
    cmd_find_from_pane(&mut target, pane, FindFlags::empty());
    event_payload_set_target(payload_pointer, &target);
    // SAFETY: the payload is newly created and remains exclusively owned until events_fire consumes it.
    let payload = &mut *payload_pointer;
    payload.set_pane(b"pane", &mut *pane);
    let pane = &*pane;
    payload.set_window(b"window", &*pane.window());
    payload.set(b"prompt_type", c_string_slice!(prompt_type_string(kind)));
    events_fire(name, payload_pointer);
}
pub unsafe fn winlink_cmp(first: *mut winlink, second: *mut winlink) -> i32 {
    (*first).idx - (*second).idx
}
pub unsafe fn window_pane_cmp(first: *mut window_pane, second: *mut window_pane) -> i32 {
    // Pane ids are a wrapping u32 sequence in the C model.
    (*first)
        .id
        .get()
        .wrapping_sub(
            (*second)
                .id
                .get(),
        ) as i32
}
pub unsafe fn winlink_find_by_window(winlinks: *mut winlinks, window: *mut window) -> *mut winlink {
    let mut link = winlinks_first(winlinks);
    while !link.is_null() {
        let winlink = &*link;
        if winlink.window() == window {
            return link;
        }
        link = winlinks_next(link);
    }
    ptr::null_mut()
}
pub unsafe fn winlink_find_by_index(winlinks: *mut winlinks, index: i32) -> *mut winlink {
    if index < 0 {
        crate::fatalx!("bad index");
    }
    match (*winlinks).get(&index) {
        Some(&key) => winlink_pointer(winlinks_model(winlinks), key),
        None => ptr::null_mut(),
    }
}
pub unsafe fn winlink_find_by_window_id(winlinks: *mut winlinks, id: WindowId) -> *mut winlink {
    let mut link = winlinks_first(winlinks);
    while !link.is_null() {
        let winlink = &*link;
        let window = &*winlink.window();
        if window.id == id {
            return link;
        }
        link = winlinks_next(link);
    }
    ptr::null_mut()
}
unsafe fn winlink_next_index(winlinks: *mut winlinks, start_index: i32) -> i32 {
    let mut index = start_index;
    loop {
        if winlink_find_by_index(winlinks, index).is_null() {
            return index;
        }
        if index == INT_MAX {
            index = 0;
        } else {
            index += 1;
        }
        if index == start_index {
            break;
        }
    }
    -1
}
pub unsafe fn winlink_count(winlinks: *mut winlinks) -> u32 {
    let mut count = 0;
    let mut link = winlinks_first(winlinks);
    while !link.is_null() {
        count += 1;
        link = winlinks_next(link);
    }
    count
}
pub unsafe fn winlink_add(winlinks: *mut winlinks, mut index: i32) -> *mut winlink {
    if index < 0 {
        index = winlink_next_index(winlinks, -index - 1);
        if index == -1 {
            return ptr::null_mut();
        }
    } else if !winlink_find_by_index(winlinks, index).is_null() {
        return ptr::null_mut();
    }
    let session = winlinks_session(winlinks);
    let model = (*session)
        .model
        .expect("registered session must have a model");
    let link = Box::new(winlink {
        idx: index,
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
        .unwrap_or_else(|_| crate::fatalx!("failed to register winlink"));
    let link = winlink_pointer(model, key);
    (*link).key = Some(key);
    winlinks_insert(winlinks, link);
    link
}

unsafe fn window_model_for_key(window: *mut window, key: WindowKey) -> ModelHandle {
    let window_ref = &*window;
    if window_ref.key != Some(key) {
        crate::fatalx!("window key mismatch");
    }
    let model = window_ref
        .model
        .expect("registered window must have a model owner");
    let registered = model.with_registry(|registry| {
        registry
            .window(key)
            .is_some_and(|registered| ptr::eq(registered, window_ref))
    });
    if !registered {
        crate::fatalx!("window is not registered with its model owner");
    }
    model
}

unsafe fn winlink_current_window_key(link: *mut winlink) -> WindowKey {
    let winlink = &*link;
    let window = winlink.window();
    let key = winlink
        .window_key
        .expect("registered winlink must have a window key");
    let _ = window_model_for_key(window, key);
    key
}

unsafe fn window_retain_link(window: *mut window, key: WindowKey) {
    let model = window_model_for_key(window, key);
    let retained = model.with_registry(|registry| {
        registry
            .retain_window_link(key)
            .is_ok()
    });
    if !retained {
        crate::fatalx!("failed to retain window link");
    }
}

unsafe fn window_release_link(window: *mut window, key: WindowKey, source: *const c_char) {
    let model = window_model_for_key(window, key);
    if window_reference_count(window) == 1 {
        events_fire_window(c"window-closed".as_ptr(), window);
    }
    let remaining = model.with_registry(|registry| {
        if registry
            .release_window_link(key)
            .is_err()
        {
            return None;
        }
        let usage = registry.window_usage(key)?;
        Some(usage.links + usage.pins)
    });
    let Some(remaining) = remaining else {
        crate::fatalx!("failed to release window link");
    };
    crate::log_debug!(
        "window_release_link: @{} {}, now {}",
        (*window)
            .id
            .get(),
        LogBytes::new(c_string_slice!(source)),
        remaining,
    );
    if remaining == 0 {
        window_destroy(window);
    }
}

pub unsafe fn winlink_set_window(link: *mut winlink, window: *mut window) {
    let key = {
        let window = &*window;
        window
            .key
            .expect("registered window must have a key")
    };
    let previous_window = {
        let winlink = &*link;
        winlink.window()
    };
    if previous_window == window {
        let _ = winlink_current_window_key(link);
        return;
    }
    if !previous_window.is_null() {
        let old_key = winlink_current_window_key(link);
        window_winlinks_remove(previous_window, link);
        window_release_link(previous_window, old_key, c"winlink_set_window".as_ptr());
    }
    let window_ref = &mut *window;
    let winlink = &mut *link;
    window_ref
        .winlinks
        .push(
            winlink
                .key
                .expect("registered winlink must have a key"),
        );
    winlink.assign_window(window_ref);
    window_retain_link(window, key);
}
pub unsafe fn winlink_remove(winlinks: *mut winlinks, link: *mut winlink) {
    let winlink = &*link;
    let window = winlink.window();
    if !window.is_null() {
        let key = winlink_current_window_key(link);
        window_winlinks_remove(window, link);
        window_release_link(window, key, c"winlink_remove".as_ptr());
    }
    winlinks_remove(winlinks, link);
    let winlink = &*link;
    let model = winlink.model;
    let key = winlink
        .key
        .expect("registered winlink must have a key");
    model
        .try_defer_free(DeferredFree::WinLink(key))
        .unwrap_or_else(|_| crate::fatalx!("out of memory"));
}
pub unsafe fn winlink_next(link: *mut winlink) -> *mut winlink {
    winlinks_next(link)
}
pub unsafe fn winlink_previous(link: *mut winlink) -> *mut winlink {
    winlinks_prev(link)
}
pub unsafe fn winlink_next_by_number(
    mut link: *mut winlink,
    session: *mut session,
    mut count: i32,
) -> *mut winlink {
    while count > 0 {
        link = winlinks_next(link);
        if link.is_null() {
            link = winlinks_first(&raw mut (*session).windows);
        }
        count -= 1;
    }
    link
}
pub unsafe fn winlink_previous_by_number(
    mut link: *mut winlink,
    session: *mut session,
    mut count: i32,
) -> *mut winlink {
    while count > 0 {
        link = winlinks_prev(link);
        if link.is_null() {
            link = winlinks_last(&raw mut (*session).windows);
        }
        count -= 1;
    }
    link
}
pub unsafe fn winlink_stack_push(stack: *mut winlink_stack, link: *mut winlink) {
    if link.is_null() {
        return;
    }
    winlink_stack_remove(stack, link);
    (*stack).insert(
        0,
        (*link)
            .key
            .expect("registered winlink must have a key"),
    );
    (*link).flags |= WINLINK_VISITED;
}
pub unsafe fn winlink_stack_remove(stack: *mut winlink_stack, link: *mut winlink) {
    if !link.is_null() && (*link).flags & WINLINK_VISITED != 0 {
        let index = (*stack)
            .iter()
            .position(|&key| Some(key) == (*link).key)
            .expect("visited link belongs to stack");
        (*stack).remove(index);
        (*link).flags &= !WINLINK_VISITED;
    }
}

/// First reverse link in insertion order.
pub unsafe fn window_winlinks_first(window: *mut window) -> *mut winlink {
    let window = &*window;
    let Some(&key) = window
        .winlinks
        .first()
    else {
        return ptr::null_mut();
    };
    let model = window
        .model
        .expect("registered window must have a model");
    winlink_pointer(model, key)
}

/// Next reverse link, looked up after the current loop body.
pub unsafe fn window_winlinks_next(window: *mut window, link: *mut winlink) -> *mut winlink {
    let window = &*window;
    let link = &*link;
    let Some(index) = window
        .winlinks
        .iter()
        .position(|&key| Some(key) == link.key)
    else {
        return ptr::null_mut();
    };
    let Some(&key) = window
        .winlinks
        .get(index + 1)
    else {
        return ptr::null_mut();
    };
    let model = window
        .model
        .expect("registered window must have a model");
    winlink_pointer(model, key)
}

/// Remove a reverse link without changing its reference count.
pub unsafe fn window_winlinks_remove(window: *mut window, link: *mut winlink) {
    let window = &mut *window;
    let link = &*link;
    let index = window
        .winlinks
        .iter()
        .position(|&key| Some(key) == link.key)
        .expect("window owns winlink");
    window
        .winlinks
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
pub unsafe fn window_find_by_id_str(value: *const c_char) -> *mut window {
    if *value != b'@' as c_char {
        return ptr::null_mut();
    }
    let Ok(id) = strtonum_bytes(c_string_slice!(value.add(1)), 0, u32::MAX.into()) else {
        return ptr::null_mut();
    };
    window_find_by_id(WindowId::new(id as u32))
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
        alerts_queued: false,
        options: ptr::null_mut(),
        winlinks: Vec::new(),
    }
}

pub unsafe fn window_find_by_id(id: WindowId) -> *mut window {
    let mut window = window_empty();
    window.id = id;
    windows_find(&raw mut window)
}
pub unsafe fn window_update_activity(window: *mut window) {
    gettimeofday(&raw mut (*window).activity_time, NULL);
    alerts_queue(window, WINDOW_ACTIVITY);
}
pub unsafe fn window_create(
    model: ModelHandle,
    sx: u32,
    sy: u32,
    mut xpixel: u32,
    mut ypixel: u32,
) -> *mut window {
    if xpixel == 0 {
        xpixel = DEFAULT_XPIXEL as u32;
    }
    if ypixel == 0 {
        ypixel = DEFAULT_YPIXEL as u32;
    }
    let mut root = Box::new(window_empty());
    root.model = Some(model);
    root.layout
        .model = Some(model);
    let id = next_window_id;
    // Wraps like C: window ids are a `u32` counter.
    next_window_id = next_window_id.wrapping_add(1);
    root.id = WindowId::new(id);
    let window = Box::as_mut(&mut root) as *mut window;
    let key = model.with_registry(|registry| registry.try_insert_window(root));
    let key = match key {
        Ok(key) => key,
        Err(_) => crate::fatalx!("failed to register window"),
    };
    {
        let window = &mut *window;
        window.key = Some(key);
        window.silence_deadline_order = Some(allocate_owner_deadline_order(model));
        window.name_deadline_order = Some(allocate_owner_deadline_order(model));
        window.offset_deadline_order = Some(allocate_owner_deadline_order(model));
        window.name = xmalloc(1).cast();
        *window.name = 0;
        window.set_active(None);
        window.lastlayout = -1;
        window.set_layout_root(None);
        window.sx = sx;
        window.sy = sy;
        window.manual_sx = sx;
        window.manual_sy = sy;
        window.xpixel = xpixel;
        window.ypixel = ypixel;
        window.options = options_create(Some(OptionParent::GlobalWindow));
        // SAFETY: the newly created option store is exclusively owned by this window.
        let options = &mut *window.options;
        window.sb = options.number(b"pane-scrollbars") as i32;
        window.sb_pos = options.number(b"pane-scrollbars-position") as i32;
    }
    windows_insert(window);
    if gettimeofday(&raw mut (*window).creation_time, NULL) != 0 {
        crate::fatal!(nix::errno::Errno::last(), "gettimeofday failed");
    }
    window_update_activity(window);
    crate::log_debug!(
        "window_create: @{} create {}x{} ({}x{})",
        (*window)
            .id
            .get(),
        sx,
        sy,
        (*window).xpixel,
        (*window).ypixel,
    );
    window
}
unsafe fn window_destroy(window: *mut window) {
    let (model, key) = {
        let window = &*window;
        let model = window
            .model
            .expect("registered window must have a model owner");
        let key = window
            .key
            .expect("registered window must have a key");
        (model, key)
    };
    if !(*window)
        .pending_lifecycle
        .is_null()
    {
        crate::fatalx!("destroying window with pending lifecycle");
    }
    crate::log_debug!(
        "window @{} destroyed ({} references)",
        (*window)
            .id
            .get(),
        window_reference_count(window),
    );
    window_unzoom(window, 0);
    windows_remove(window);
    layout_free(&mut *window, false);
    if let Some(saved_root) = (*window).saved_layout_root() {
        let mut detached_panes = Vec::new();
        (*window)
            .layout
            .remove_subtree(saved_root, false, &mut detached_panes);
        (*window).set_saved_layout_root(None);
    }
    free(
        (*window)
            .old_layout
            .cast(),
    );
    menu_destroy(window);
    window_destroy_panes(window);
    model.remove_deadline_owner(DeadlineOwner::Window(key));
    options_free((*window).options);
    free(
        (*window)
            .name
            .cast(),
    );
    (*window).destroyed = true;
    let removed = model.with_registry(|registry| registry.take_destroyed_window_if_orphaned(key));
    match removed {
        Ok(Some(root)) => drop(root),
        Ok(None) => {}
        Err(_) => crate::fatalx!("failed to remove window root"),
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
pub unsafe fn window_pane_destroy_ready(pane: *mut window_pane) -> i32 {
    let mut bytes_available = 0;
    #[cfg(soma_internal_resource_probe)]
    if window_pane_pipe_fd(pane).is_some() {
        crate::runtime::probe::observe_pipe_queue(
            (*pane)
                .id
                .get(),
            "destroy_ready",
            window_pane_pipe_queue(pane),
        );
    }
    if window_pane_pipe_fd(pane).is_some() && window_pane_pipe_queue(pane) != 0 {
        return 0;
    }
    let pane_fd = match window_pane_fd(pane) {
        Some(fd) => fd,
        None => -1,
    };
    if ioctl(pane_fd, FIONREAD as u64, &raw mut bytes_available) != -1 && bytes_available > 0 {
        return 0;
    }
    let pane = &*pane;
    if !pane
        .flags
        .contains(PaneFlags::EXITED)
    {
        return 0;
    }
    if !pane
        .wait_item
        .is_null()
        && !pane
            .flags
            .contains(PaneFlags::STATUSREADY)
    {
        return 0;
    }
    if !pane
        .editor
        .is_null()
        && !pane
            .flags
            .contains(PaneFlags::STATUSREADY)
    {
        return 0;
    }
    1
}
pub unsafe fn window_add_ref(window_pointer: *mut window, source: *const i8) {
    let key = (*window_pointer)
        .key
        .expect("registered window must have a key");
    let model = window_model_for_key(window_pointer, key);
    let pinned = model.with_registry(|registry| {
        registry
            .pin_window(key)
            .is_ok()
    });
    if !pinned {
        crate::fatalx!("failed to pin window");
    }
    let references = window_reference_count(window_pointer);
    crate::log_debug!(
        "window_add_ref: @{} {}, now {}",
        (*window_pointer)
            .id
            .get(),
        crate::app::log::LogBytes::new(c_string_slice!(source)),
        references
    );
}

pub(crate) unsafe fn window_reference_count(window_pointer: *mut window) -> usize {
    let key = (*window_pointer)
        .key
        .expect("registered window must have a key");
    let model = window_model_for_key(window_pointer, key);
    let Some(references) = model.with_registry(|registry| registry.window_usage(key)) else {
        crate::fatalx!("invalid window reference count");
    };
    references.links + references.pins
}

pub unsafe fn window_remove_ref(window_pointer: *mut window, source: *const i8) {
    let key = (*window_pointer)
        .key
        .expect("registered window must have a key");
    let model = window_model_for_key(window_pointer, key);
    if window_reference_count(window_pointer) == 1 {
        events_fire_window(
            b"window-closed\0"
                .as_ptr()
                .cast(),
            window_pointer,
        );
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
            .map(|usage| usage.links + usage.pins)
    });
    let Some(remaining) = remaining else {
        crate::fatalx!("failed to unpin window");
    };
    crate::log_debug!(
        "window_remove_ref: @{} {}, now {}",
        (*window_pointer)
            .id
            .get(),
        crate::app::log::LogBytes::new(c_string_slice!(source)),
        remaining
    );
    if remaining == 0 {
        window_destroy(window_pointer);
    }
}
pub unsafe fn window_pane_add_ref(pane_pointer: *mut window_pane, source: *const i8) {
    (*pane_pointer).references += 1;
    crate::log_debug!(
        "window_pane_add_ref: %{} {}, now {}",
        (*pane_pointer)
            .id
            .get(),
        crate::app::log::LogBytes::new(c_string_slice!(source)),
        (*pane_pointer).references
    );
}
pub unsafe fn window_pane_remove_ref(pane_pointer: *mut window_pane, source: *const i8) {
    (*pane_pointer).references -= 1;
    crate::log_debug!(
        "window_pane_remove_ref: %{} {}, now {}",
        (*pane_pointer)
            .id
            .get(),
        crate::app::log::LogBytes::new(c_string_slice!(source)),
        (*pane_pointer).references
    );
    if (*pane_pointer).references == 0 {
        window_pane_free(pane_pointer);
    }
}
pub unsafe fn window_set_name(window_pointer: *mut window, new_name: *const i8, untrusted: i32) {
    let Some(name) = clean_name_bytes(c_string_slice!(new_name), untrusted != 0) else {
        return;
    };
    let name = build_c_string_or_fatal(|value| value.bytes(&name));
    let previous_name = xstrdup((*window_pointer).name);
    free(
        (*window_pointer)
            .name
            .cast(),
    );
    (*window_pointer).name = xstrdup(name.as_ptr());
    window_fire_renamed(window_pointer, previous_name);
    free(previous_name.cast());
}
pub unsafe fn window_resize(
    window_pointer: *mut window,
    width: u32,
    height: u32,
    mut horizontal_pixels: i32,
    mut vertical_pixels: i32,
) {
    if horizontal_pixels == 0 {
        horizontal_pixels = DEFAULT_XPIXEL;
    }
    if vertical_pixels == 0 {
        vertical_pixels = DEFAULT_YPIXEL;
    }
    crate::log_debug!(
        "window_resize: @{} resize {}x{} ({}x{})",
        (*window_pointer)
            .id
            .get(),
        width,
        height,
        if horizontal_pixels == -1 {
            (*window_pointer).xpixel
        } else {
            horizontal_pixels as u32
        },
        if vertical_pixels == -1 {
            (*window_pointer).ypixel
        } else {
            vertical_pixels as u32
        }
    );
    (*window_pointer).sx = width;
    (*window_pointer).sy = height;
    if !(*window_pointer)
        .menu
        .is_null()
    {
        menu_resize((*window_pointer).menu, window_pointer);
        server_redraw_window(window_pointer);
    }
    if horizontal_pixels != -1 {
        (*window_pointer).xpixel = horizontal_pixels as u32;
    }
    if vertical_pixels != -1 {
        (*window_pointer).ypixel = vertical_pixels as u32;
    }
    redraw_invalidate_scene(window_pointer);
}
pub unsafe fn window_pane_send_resize(pane_pointer: *mut window_pane, width: u32, height: u32) {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let mut terminal_size = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let Some(fd) = window_pane_fd(pane_pointer) else {
        return;
    };
    crate::log_debug!(
        "window_pane_send_resize: %{} resize to {},{}",
        pane.id
            .get(),
        width,
        height
    );
    terminal_size.ws_col = width as u16;
    terminal_size.ws_row = height as u16;
    // winsize stores only the low 16 bits.
    let window = &*window_pointer;
    terminal_size.ws_xpixel = (window.xpixel as u64 * u64::from(terminal_size.ws_col)) as u16;
    terminal_size.ws_ypixel = (window.ypixel as u64 * u64::from(terminal_size.ws_row)) as u16;
    if ioctl(fd, TIOCSWINSZ as u64, &raw mut terminal_size) == -1 {
        crate::fatal!(nix::errno::Errno::last(), "ioctl failed");
    }
}
pub unsafe fn window_has_floating_panes(window_pointer: *mut window) -> i32 {
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if window_pane_is_floating(pane_pointer) != 0 {
            return 1;
        }
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    0
}
pub unsafe fn window_has_pane(window_pointer: *mut window, pane_pointer: *mut window_pane) -> i32 {
    let Some(pane) = pane_pointer.as_ref() else {
        return 0;
    };
    (*window_pointer)
        .panes
        .contains(&pane.model_key()) as i32
}
pub unsafe fn window_pane_contains(pane_pointer: *mut window_pane, x: u32, y: u32) -> i32 {
    let mut xoff: i32 = 0;
    let mut yoff: i32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if window_pane_is_visible(pane_pointer) == 0 {
        return 0;
    }
    window_pane_full_size_offset(pane_pointer, &raw mut xoff, &raw mut yoff, &raw mut sx, &raw mut sy);
    if window_pane_is_floating(pane_pointer) == 0 {
        if (x as i32) < xoff || x > (xoff + sx as i32) as u32 {
            return 0;
        }
        if (y as i32) < yoff || y > (yoff + sy as i32) as u32 {
            return 0;
        }
    } else if window_pane_get_pane_lines(pane_pointer).0 == pane_lines::PANE_LINES_NONE.0 {
        if (x as i32) < xoff || x as i32 >= xoff + sx as i32 {
            return 0;
        }
        if (y as i32) < yoff || y as i32 >= yoff + sy as i32 {
            return 0;
        }
    } else {
        if (x as i32) < xoff - 1 || x > (xoff + sx as i32) as u32 {
            return 0;
        }
        if (y as i32) < yoff - 1 || y > (yoff + sy as i32) as u32 {
            return 0;
        }
    }
    1
}
pub unsafe fn window_update_focus(window_pointer: *mut window) {
    if !window_pointer.is_null() {
        let window = &*window_pointer;
        crate::log_debug!(
            "window_update_focus: @{}",
            window
                .id
                .get()
        );
        window_pane_update_focus(window.active());
    }
}
pub unsafe fn window_pane_update_focus(pane_pointer: *mut window_pane) {
    let mut client_pointer: *mut client = ptr::null_mut();
    let mut focused = false;
    if !pane_pointer.is_null() {
        let pane = &*pane_pointer;
        if pane
            .flags
            .contains(PaneFlags::EXITED)
        {
            return;
        }
        let window_pointer = pane.window();
        let window = &*window_pointer;
        if pane_pointer != window.active() {
            focused = false;
        } else {
            client_pointer = server_clients.tqh_first;
            while !client_pointer.is_null() {
                let client = &*client_pointer;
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
                    focused = true;
                    break;
                } else {
                    client_pointer = client
                        .entry
                        .tqe_next;
                }
            }
        }
        let was_focused = pane
            .flags
            .contains(PaneFlags::FOCUSED);
        if !focused && was_focused {
            crate::log_debug!(
                "window_pane_update_focus: %{} focus out",
                pane.id
                    .get()
            );
            if pane
                .base
                .mode
                .contains(ScreenMode::FOCUS_EVENTS)
            {
                window_pane_write(pane_pointer, b"\x1B[O");
            }
            events_fire_pane(
                b"pane-focus-out\0"
                    .as_ptr()
                    .cast(),
                pane_pointer,
            );
            let pane = &mut *pane_pointer;
            pane.flags
                .remove(PaneFlags::FOCUSED);
        } else if focused && !was_focused {
            crate::log_debug!(
                "window_pane_update_focus: %{} focus in",
                pane.id
                    .get()
            );
            if pane
                .base
                .mode
                .contains(ScreenMode::FOCUS_EVENTS)
            {
                window_pane_write(pane_pointer, b"\x1B[I");
            }
            events_fire_pane(
                b"pane-focus-in\0"
                    .as_ptr()
                    .cast(),
                pane_pointer,
            );
            let pane = &mut *pane_pointer;
            pane.flags
                .insert(PaneFlags::FOCUSED);
        } else {
            crate::log_debug!(
                "window_pane_update_focus: %{} focus unchanged",
                pane.id
                    .get()
            );
        }
    }
}
pub unsafe fn window_set_active_pane(
    window_pointer: *mut window,
    pane_pointer: *mut window_pane,
    notify: i32,
) -> i32 {
    crate::log_debug!(
        "window_set_active_pane: pane %{}",
        (*pane_pointer)
            .id
            .get()
    );
    let window = &mut *window_pointer;
    if pane_pointer == window.active() {
        return 0;
    }
    let modal = window.modal();
    if !modal.is_null() && pane_pointer != modal {
        return 0;
    }
    let zoomed = window.flags & WINDOW_ZOOMED != 0;
    if zoomed && window_pane_is_visible(pane_pointer) == 0 {
        window_unzoom(window_pointer, 1);
    }
    let window = &mut *window_pointer;
    let previous_active = window.active();
    window_pane_stack_remove(&raw mut window.last_panes, pane_pointer);
    window_pane_stack_push(&raw mut window.last_panes, previous_active);
    window.set_active(pane_pointer.as_ref());
    let c2rust_fresh1 = next_active_point;
    // Wraps like C: active-pane order is a `u32` sequence.
    next_active_point = next_active_point.wrapping_add(1);
    let active_pointer = window.active();
    let active_pane = &mut *active_pointer;
    active_pane.active_point = c2rust_fresh1;
    active_pane
        .flags
        .insert(PaneFlags::CHANGED);
    if (&mut *global_options).number(b"focus-events") != 0 {
        window_pane_update_focus(previous_active);
        window_pane_update_focus(active_pointer);
    }
    tty_update_window_offset(window_pointer);
    server_redraw_window(window_pointer);
    if notify != 0 {
        window_fire_pane_changed(window_pointer, active_pointer, previous_active);
    }
    1
}
fn window_pane_get_palette(pane: &window_pane, colour: Colour) -> Option<Colour> {
    pane.palette
        .get(colour)
}
pub unsafe fn window_redraw_active_switch(window_pointer: *mut window, mut pane_pointer: *mut window_pane) {
    let window = &*window_pointer;
    let modal = window.modal();
    if !modal.is_null() && pane_pointer != modal {
        return;
    }
    if pane_pointer == window.active() {
        return;
    }
    loop {
        let pane = &mut *pane_pointer;
        let cached = &raw mut pane.cached_gc;
        let cached_active = &raw mut pane.cached_active_gc;
        if grid_cells_look_equal(cached, cached_active) == 0 {
            pane.flags
                .insert(PaneFlags::REDRAW);
        } else if pane.cached_dim != pane.cached_active_dim {
            pane.flags
                .insert(PaneFlags::REDRAW);
        } else {
            let foreground = window_pane_get_palette(pane, (*cached).foreground);
            let active_foreground = window_pane_get_palette(pane, (*cached_active).foreground);
            if foreground != active_foreground {
                pane.flags
                    .insert(PaneFlags::REDRAW);
            } else {
                let background = window_pane_get_palette(pane, (*cached).background);
                let active_background = window_pane_get_palette(pane, (*cached_active).background);
                if background != active_background {
                    pane.flags
                        .insert(PaneFlags::REDRAW);
                }
            }
        }
        let active = {
            let window = &*window_pointer;
            window.active()
        };
        if pane_pointer == active {
            break;
        }
        if window_pane_is_floating(pane_pointer) != 0 {
            window_pane_z_move(window_pointer, pane_pointer, 0);
            (*pane_pointer)
                .flags
                .insert(PaneFlags::REDRAW);
            redraw_invalidate_scene(window_pointer);
        }
        let window = &*window_pointer;
        pane_pointer = window.active();
        if pane_pointer.is_null() {
            break;
        }
    }
}
pub unsafe fn window_get_active_at(window_pointer: *mut window, x: u32, y: u32) -> *mut window_pane {
    let mut xoff: i32 = 0;
    let mut yoff: i32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let pane_status = window_get_pane_status(window_pointer);
    let window = &*window_pointer;
    let modal = window.modal();
    if !modal.is_null() {
        if window_pane_contains(modal, x, y) != 0 {
            return modal;
        }
        return ptr::null_mut();
    }
    if pane_status == PANE_STATUS_TOP {
        let mut pane_pointer = window_pane_zfirst(window_pointer);
        while !pane_pointer.is_null() {
            if window_pane_is_visible(pane_pointer) != 0 && window_pane_is_floating(pane_pointer) == 0 {
                window_pane_full_size_offset(
                    pane_pointer,
                    &raw mut xoff,
                    &raw mut yoff,
                    &raw mut sx,
                    &raw mut sy,
                );
                if !((x as i32) < xoff || x > (xoff + sx as i32) as u32) {
                    if y as i32 == yoff - 1 {
                        return pane_pointer;
                    }
                }
            }
            pane_pointer = window_pane_znext(window_pointer, pane_pointer);
        }
    }
    let mut pane_pointer = window_pane_zfirst(window_pointer);
    while !pane_pointer.is_null() {
        's_73: {
            if window_pane_is_visible(pane_pointer) != 0 {
                window_pane_full_size_offset(
                    pane_pointer,
                    &raw mut xoff,
                    &raw mut yoff,
                    &raw mut sx,
                    &raw mut sy,
                );
                if window_pane_is_floating(pane_pointer) == 0 {
                    if (x as i32) < xoff || x > (xoff + sx as i32) as u32 {
                        break 's_73;
                    } else if pane_status == PANE_STATUS_TOP {
                        if (y as i32) < yoff - 1 || y > (yoff + sy as i32) as u32 {
                            break 's_73;
                        }
                    } else if (y as i32) < yoff || y > (yoff + sy as i32) as u32 {
                        break 's_73;
                    }
                } else if window_pane_get_pane_lines(pane_pointer).0 == pane_lines::PANE_LINES_NONE.0 {
                    if (x as i32) < xoff || x as i32 >= xoff + sx as i32 {
                        break 's_73;
                    } else if (y as i32) < yoff || y as i32 >= yoff + sy as i32 {
                        break 's_73;
                    }
                } else if (x as i32) < xoff - 1 || x > (xoff + sx as i32) as u32 {
                    break 's_73;
                } else if (y as i32) < yoff - 1 || y > (yoff + sy as i32) as u32 {
                    break 's_73;
                }
                return pane_pointer;
            }
        }
        pane_pointer = window_pane_znext(window_pointer, pane_pointer);
    }
    ptr::null_mut()
}
pub unsafe fn window_find_string(window_pointer: *mut window, value: *const i8) -> *mut window_pane {
    let mut x = (*window_pointer).sx / 2;
    let mut y = (*window_pointer).sy / 2;
    let mut top = 0;
    let mut bottom = (*window_pointer).sy - 1;
    let status = window_get_pane_status(window_pointer);
    if status == PANE_STATUS_TOP {
        top += 1;
    } else if status == PANE_STATUS_BOTTOM {
        // A one-row window with a bottom pane border has no interior row.
        bottom = bottom.wrapping_sub(1);
    }
    if strcasecmp(
        value,
        b"top\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        y = top;
    } else if strcasecmp(
        value,
        b"bottom\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        y = bottom;
    } else if strcasecmp(
        value,
        b"left\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = 0;
    } else if strcasecmp(
        value,
        b"right\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = (*window_pointer).sx - 1;
    } else if strcasecmp(
        value,
        b"top-left\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = 0;
        y = top;
    } else if strcasecmp(
        value,
        b"top-right\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = (*window_pointer).sx - 1;
        y = top;
    } else if strcasecmp(
        value,
        b"bottom-left\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = 0;
        y = bottom;
    } else if strcasecmp(
        value,
        b"bottom-right\0"
            .as_ptr()
            .cast(),
    ) == 0
    {
        x = (*window_pointer).sx - 1;
        y = bottom;
    } else {
        return ptr::null_mut();
    }
    window_get_active_at(window_pointer, x, y)
}
pub unsafe fn window_zoom(pane_pointer: *mut window_pane) -> i32 {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    if (*window_pointer).flags & WINDOW_ZOOMED != 0 {
        return -1;
    }
    if window_count_panes(window_pointer, 1) == 1 {
        return -1;
    }
    let window = &*window_pointer;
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
    if active_pointer != pane_pointer && !active_allows_zoom {
        window_set_active_pane(window_pointer, pane_pointer, 1);
    }
    (*pane_pointer)
        .flags
        .insert(PaneFlags::ZOOMED);
    let mut current_pane = window_pane_first(window_pointer);
    while !current_pane.is_null() {
        let pane = &mut *current_pane;
        pane.set_saved_layout_cell(pane.layout_cell());
        pane.set_layout_cell(None);
        current_pane = window_pane_next(window_pointer, current_pane);
    }
    let window = &mut *window_pointer;
    window.set_saved_layout_root(window.layout_root());
    layout_init(&mut *window_pointer, &mut *pane_pointer);
    current_pane = window_pane_first(window_pointer);
    while !current_pane.is_null() {
        let pane = &*current_pane;
        if current_pane != pane_pointer
            && pane
                .flags
                .contains(PaneFlags::FLOATOVERZOOM)
        {
            if let Some(saved_cell) = pane.saved_layout_cell() {
                if (*window_pointer)
                    .layout
                    .is_floating(saved_cell)
                {
                    let geometry = (*window_pointer)
                        .layout
                        .geometry(saved_cell);
                    let cell = layout_floating_pane(&mut *window_pointer, Some(&*pane_pointer), geometry);
                    layout_assign_pane(&mut *window_pointer, cell, &mut *current_pane, false);
                }
            }
        }
        current_pane = window_pane_next(window_pointer, current_pane);
    }
    let saved_cell = (*pane_pointer)
        .saved_layout_cell()
        .expect("zoomed pane must have a saved cell");
    if (*window_pointer)
        .layout
        .is_floating(saved_cell)
    {
        let window = &*window_pointer;
        let back = window
            .z_order
            .len()
            - 1;
        window_pane_z_move(window_pointer, pane_pointer, back);
    }
    (*window_pointer).flags |= WINDOW_ZOOMED;
    events_fire_window(
        b"window-zoomed\0"
            .as_ptr()
            .cast(),
        window_pointer,
    );
    events_fire_window(
        b"window-layout-changed\0"
            .as_ptr()
            .cast(),
        window_pointer,
    );
    redraw_invalidate_scene(window_pointer);
    0
}
pub unsafe fn window_unzoom(window_pointer: *mut window, notify: i32) -> i32 {
    let mut zoomed_pane: *mut window_pane = ptr::null_mut();
    if !(*window_pointer).flags & WINDOW_ZOOMED != 0 {
        return -1;
    }
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if (*pane_pointer)
            .flags
            .contains(PaneFlags::ZOOMED)
        {
            zoomed_pane = pane_pointer;
        }
        if (*pane_pointer)
            .flags
            .contains(PaneFlags::FLOATOVERZOOM)
        {
            if !(*pane_pointer)
                .flags
                .contains(PaneFlags::ZOOMED)
            {
                let pane = &*pane_pointer;
                if let (Some(saved), Some(current)) = (pane.saved_layout_cell(), pane.layout_cell()) {
                    let geometry = (*window_pointer)
                        .layout
                        .geometry(current);
                    let floating_geometry = (*window_pointer)
                        .layout
                        .floating_geometry(current);
                    (*window_pointer)
                        .layout
                        .set_geometry(saved, geometry);
                    (*window_pointer)
                        .layout
                        .set_floating_geometry(saved, floating_geometry);
                }
            }
        }
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    (*window_pointer).flags &= !WINDOW_ZOOMED;
    layout_free(&mut *window_pointer, false);
    let window = &mut *window_pointer;
    window.set_layout_root(window.saved_layout_root());
    window.set_saved_layout_root(None);
    pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        let pane = &mut *pane_pointer;
        pane.set_layout_cell(pane.saved_layout_cell());
        pane.set_saved_layout_cell(None);
        pane.flags
            .remove(PaneFlags::ZOOMED);
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    if !zoomed_pane.is_null() && window_pane_is_floating(zoomed_pane) != 0 {
        let window = &*window_pointer;
        if zoomed_pane == window.active() {
            window_pane_z_move(window_pointer, zoomed_pane, 0);
        } else {
            window_pane_z_back(window_pointer, zoomed_pane);
        }
    }
    layout_fix_panes(&mut *window_pointer, None);
    if notify != 0 {
        events_fire_window(
            b"window-unzoomed\0"
                .as_ptr()
                .cast(),
            window_pointer,
        );
        events_fire_window(
            b"window-layout-changed\0"
                .as_ptr()
                .cast(),
            window_pointer,
        );
    }
    redraw_invalidate_scene(window_pointer);
    0
}
pub unsafe fn window_zoomed_pane(window_pointer: *mut window) -> *mut window_pane {
    if !(*window_pointer).flags & WINDOW_ZOOMED != 0 {
        return ptr::null_mut();
    }
    let mut pane_pointer = window_pane_zlast(window_pointer);
    while !pane_pointer.is_null() {
        if (*pane_pointer)
            .layout_cell()
            .is_some()
            && window_pane_is_floating(pane_pointer) == 0
        {
            return pane_pointer;
        }
        pane_pointer = window_pane_zprevious(window_pointer, pane_pointer);
    }
    ptr::null_mut()
}
pub unsafe fn window_active_pane_is_over_zoom(window_pointer: *mut window) -> i32 {
    let window = &*window_pointer;
    if !window.flags & WINDOW_ZOOMED != 0 {
        return 0;
    }
    let active_pointer = window.active();
    if active_pointer.is_null() {
        return 0;
    }
    let active_pane = &*active_pointer;
    if !active_pane
        .flags
        .contains(PaneFlags::FLOATOVERZOOM)
    {
        return 0;
    }
    window_pane_is_floating(active_pointer)
}
pub unsafe fn window_push_zoom(window_pointer: *mut window, always: i32, flag: i32) -> i32 {
    let zoomed_pane = window_zoomed_pane(window_pointer);
    crate::log_debug!(
        "window_push_zoom: @{} {}",
        (*window_pointer)
            .id
            .get(),
        (flag != 0 && (*window_pointer).flags & WINDOW_ZOOMED != 0) as i32
    );
    if flag != 0 && (always != 0 || (*window_pointer).flags & WINDOW_ZOOMED != 0) {
        (*window_pointer).flags |= WINDOW_WASZOOMED;
    } else {
        (*window_pointer).flags &= !WINDOW_WASZOOMED;
    }
    let window = &mut *window_pointer;
    if window.flags & WINDOW_WASZOOMED != 0 {
        window.set_was_zoomed(zoomed_pane.as_ref());
    } else {
        window.set_was_zoomed(None);
    }
    (window_unzoom(window_pointer, 1) == 0) as i32
}
pub unsafe fn window_pop_zoom(window_pointer: *mut window) -> i32 {
    let window = &mut *window_pointer;
    let mut pane_pointer = window.was_zoomed();
    crate::log_debug!(
        "window_pop_zoom: @{} {}",
        window
            .id
            .get(),
        (window.flags & WINDOW_WASZOOMED != 0) as i32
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
                pane_pointer = active_pointer;
            }
        }
        if pane_pointer.is_null() || window_has_pane(window_pointer, pane_pointer) == 0 {
            let window = &*window_pointer;
            pane_pointer = window.active();
        }
        if !pane_pointer.is_null() {
            return (window_zoom(pane_pointer) == 0) as i32;
        }
    }
    0
}
pub unsafe fn window_add_pane(
    window_pointer: *mut window,
    mut other_pane: *mut window_pane,
    history_limit: u32,
    flags: i32,
) -> *mut window_pane {
    if other_pane.is_null() {
        let window = &*window_pointer;
        other_pane = window.active();
    }
    let pane_pointer =
        window_pane_create(window_pointer, (*window_pointer).sx, (*window_pointer).sy, history_limit);
    let pane_key = (*pane_pointer).model_key();
    if (*window_pointer)
        .panes
        .is_empty()
    {
        crate::log_debug!(
            "window_add_pane: @{} at start",
            (*window_pointer)
                .id
                .get()
        );
        (*window_pointer)
            .panes
            .push(pane_key);
    } else if flags & SPAWN_BEFORE != 0 {
        crate::log_debug!(
            "window_add_pane: @{} before %{}",
            (*window_pointer)
                .id
                .get(),
            (*pane_pointer)
                .id
                .get()
        );
        if flags & SPAWN_FULLSIZE != 0 {
            (*window_pointer)
                .panes
                .insert(0, pane_key);
        } else {
            let other_key = (*other_pane).model_key();
            let index = (*window_pointer)
                .panes
                .iter()
                .position(|key| *key == other_key)
                .expect("pane not in window");
            (*window_pointer)
                .panes
                .insert(index, pane_key);
        }
    } else {
        crate::log_debug!(
            "window_add_pane: @{} after %{}",
            (*window_pointer)
                .id
                .get(),
            (*pane_pointer)
                .id
                .get()
        );
        if flags & (SPAWN_FULLSIZE | SPAWN_FLOATING) != 0 {
            (*window_pointer)
                .panes
                .push(pane_key);
        } else {
            let other_key = (*other_pane).model_key();
            let index = (*window_pointer)
                .panes
                .iter()
                .position(|key| *key == other_key)
                .expect("pane not in window");
            (*window_pointer)
                .panes
                .insert(index + 1, pane_key);
        }
    }
    if !flags & SPAWN_FLOATING != 0 {
        (*window_pointer)
            .z_order
            .push(pane_key);
    } else {
        let window = &mut *window_pointer;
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
    redraw_invalidate_scene(window_pointer);
    pane_pointer
}
pub unsafe fn window_lost_pane(
    window_pointer: *mut window,
    pane_pointer: *mut window_pane,
    previous_pane: *mut window_pane,
    next_pane: *mut window_pane,
) {
    crate::log_debug!(
        "window_lost_pane: @{} pane %{}",
        (*window_pointer)
            .id
            .get(),
        (*pane_pointer)
            .id
            .get()
    );
    if pane_pointer == marked_pane_state().pane() {
        server_clear_marked();
    }
    let (was_active, was_modal) = {
        let window = &mut *window_pointer;
        if pane_pointer == window.modal_last() {
            window.set_modal_last(None);
        }
        if pane_pointer == window.was_zoomed() {
            window.set_was_zoomed(None);
        }
        window_pane_stack_remove(&raw mut window.last_panes, pane_pointer);
        (pane_pointer == window.active(), pane_pointer == window.modal())
    };
    if was_active {
        let mut last_pane = ptr::null_mut();
        if was_modal {
            let window = &mut *window_pointer;
            last_pane = window.modal_last();
            window.set_modal(None);
            window.set_modal_last(None);
        }
        if !last_pane.is_null() && window_has_pane(window_pointer, last_pane) != 0 {
            let window = &mut *window_pointer;
            window.set_active(last_pane.as_ref());
        } else {
            let previous_active = window_pane_last_first(window_pointer);
            let window = &mut *window_pointer;
            window.set_active(previous_active.as_ref());
        }
        let window = &mut *window_pointer;
        if window
            .active()
            .is_null()
        {
            window.set_active(previous_pane.as_ref());
            if window
                .active()
                .is_null()
            {
                window.set_active(next_pane.as_ref());
            }
        }
        let active_pointer = window.active();
        if !active_pointer.is_null() {
            window_pane_stack_remove(&raw mut window.last_panes, active_pointer);
            let active_pane = &mut *active_pointer;
            active_pane
                .flags
                .insert(PaneFlags::CHANGED);
            window_fire_pane_changed(window_pointer, active_pointer, pane_pointer);
            window_update_focus(window_pointer);
        }
    } else if was_modal {
        let window = &mut *window_pointer;
        window.set_modal(None);
        window.set_modal_last(None);
    }
    redraw_invalidate_scene(window_pointer);
}
pub unsafe fn window_remove_pane(window_pointer: *mut window, pane_pointer: *mut window_pane) {
    let previous_pane = window_pane_previous(window_pointer, pane_pointer);
    let next_pane = window_pane_next(window_pointer, pane_pointer);
    window_lost_pane(window_pointer, pane_pointer, previous_pane, next_pane);
    let key = (*pane_pointer).model_key();
    (*window_pointer)
        .panes
        .retain(|pane| *pane != key);
    (*window_pointer)
        .z_order
        .retain(|pane| *pane != key);
    redraw_invalidate_scene(window_pointer);
    window_pane_destroy(pane_pointer);
}
pub unsafe fn window_pane_at_index(window_pointer: *mut window, index: u32) -> *mut window_pane {
    let mut current_index = (&mut *(*window_pointer).options).number(b"pane-base-index") as u32;
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if current_index == index {
            return pane_pointer;
        }
        current_index += 1;
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    ptr::null_mut()
}
pub unsafe fn window_pane_next_by_number(
    window_pointer: *mut window,
    mut pane_pointer: *mut window_pane,
    mut count: u32,
) -> *mut window_pane {
    while count > 0 {
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
        if pane_pointer.is_null() {
            pane_pointer = window_pane_first(window_pointer);
        }
        count -= 1;
    }
    pane_pointer
}
pub unsafe fn window_pane_previous_by_number(
    window_pointer: *mut window,
    mut pane_pointer: *mut window_pane,
    mut count: u32,
) -> *mut window_pane {
    while count > 0 {
        pane_pointer = window_pane_previous(window_pointer, pane_pointer);
        if pane_pointer.is_null() {
            pane_pointer = window_pane_last(window_pointer);
        }
        count -= 1;
    }
    pane_pointer
}
pub unsafe fn window_pane_index(pane_pointer: *mut window_pane, index: *mut u32) -> i32 {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    *index = (&mut *(*window_pointer).options).number(b"pane-base-index") as u32;
    let mut candidate = window_pane_first(window_pointer);
    while !candidate.is_null() {
        if pane_pointer == candidate {
            return 0;
        }
        *index += 1;
        candidate = window_pane_next(window_pointer, candidate);
    }
    -1
}
pub unsafe fn window_pane_zindex(pane_pointer: *mut window_pane, index: *mut u32) -> i32 {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    *index = 0;
    let mut candidate = window_pane_zfirst(window_pointer);
    while !candidate.is_null() {
        if candidate == pane_pointer {
            if window_pane_is_floating(pane_pointer) == 0 {
                *index += 1;
            }
            return 0;
        }
        if window_pane_is_floating(candidate) != 0 {
            *index += 1;
        }
        candidate = window_pane_znext(window_pointer, candidate);
    }
    -1
}
pub unsafe fn window_pane_last_index(pane_pointer: *mut window_pane, index: *mut u32) -> i32 {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    *index = 0;
    let mut candidate = window_pane_last_first(window_pointer);
    while !candidate.is_null() {
        if candidate == pane_pointer {
            return 0;
        }
        *index += 1;
        candidate = window_pane_last_next(window_pointer, candidate);
    }
    -1
}
pub unsafe fn window_count_panes(window_pointer: *mut window, with_floating: i32) -> u32 {
    let mut count = 0;
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if with_floating != 0 || window_pane_is_floating(pane_pointer) == 0 {
            count += 1;
        }
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    count
}
pub unsafe fn window_destroy_panes(window_pointer: *mut window) {
    while let Some(key) = (*window_pointer)
        .last_panes
        .first()
        .copied()
    {
        let pane_pointer = (*window_pointer).selected_pane(Some(key));
        window_pane_stack_remove(&raw mut (*window_pointer).last_panes, pane_pointer);
    }
    while let Some(key) = (*window_pointer)
        .panes
        .first()
        .copied()
    {
        (*window_pointer)
            .panes
            .remove(0);
        (*window_pointer)
            .z_order
            .retain(|pane| *pane != key);
        let pane_pointer = (*window_pointer).selected_pane(Some(key));
        window_pane_destroy(pane_pointer);
    }
}
pub unsafe fn window_printable_flags(winlink_pointer: *mut winlink, escape: i32) -> *const i8 {
    let winlink = &*winlink_pointer;
    let session_pointer = winlink.session();
    let session = &*session_pointer;
    static mut flags: [i8; 32] = [0; 32];
    let mut position = 0;
    if winlink.flags & WINLINK_ACTIVITY != 0 {
        flags[position] = b'#' as i8;
        position += 1;
        if escape != 0 {
            flags[position] = b'#' as i8;
            position += 1;
        }
    }
    if winlink.flags & WINLINK_BELL != 0 {
        flags[position] = b'!' as i8;
        position += 1;
    }
    if winlink.flags & WINLINK_SILENCE != 0 {
        flags[position] = b'~' as i8;
        position += 1;
    }
    if winlink_pointer == session.current() {
        flags[position] = b'*' as i8;
        position += 1;
    }
    if winlink_pointer == session.last_link() {
        flags[position] = b'-' as i8;
        position += 1;
    }
    if server_check_marked() != 0 && winlink_pointer == marked_pane_state().winlink() {
        flags[position] = b'M' as i8;
        position += 1;
    }
    let linked_window = winlink.window();
    let window = &*linked_window;
    if !window
        .modal()
        .is_null()
    {
        flags[position] = b'O' as i8;
        position += 1;
    }
    if window.flags & WINDOW_ZOOMED != 0 {
        flags[position] = b'Z' as i8;
        position += 1;
    }
    flags[position] = 0;
    (&raw mut flags).cast()
}
pub unsafe fn window_pane_printable_flags(pane_pointer: *mut window_pane) -> *const i8 {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    static mut flags: [i8; 32] = [0; 32];
    let mut position = 0;
    if pane_pointer == window.active() {
        flags[position] = b'*' as i8;
        position += 1;
    }
    if pane_pointer == window_pane_last_first(window_pointer) {
        flags[position] = b'-' as i8;
        position += 1;
    }
    if pane
        .flags
        .contains(PaneFlags::ZOOMED)
    {
        flags[position] = b'Z' as i8;
        position += 1;
    }
    if window_pane_is_floating(pane_pointer) != 0 {
        flags[position] = b'F' as i8;
        position += 1;
    }
    if pane
        .flags
        .contains(PaneFlags::FLOATOVERZOOM)
    {
        flags[position] = b'A' as i8;
        position += 1;
    }
    if pane_pointer == window.modal() {
        flags[position] = b'O' as i8;
        position += 1;
    }
    flags[position] = 0;
    (&raw mut flags).cast()
}
pub unsafe fn window_pane_find_by_id_str(value: *const i8) -> *mut window_pane {
    if *value != b'%' as i8 {
        return ptr::null_mut();
    }
    let Ok(id) = strtonum_bytes(c_string_slice!(value.add(1)), 0, UINT_MAX as i64) else {
        return ptr::null_mut();
    };
    window_pane_find_by_id(PaneId::new(id as u32))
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

pub fn window_pane_find_by_id(id: PaneId) -> *mut window_pane {
    let mut pane = window_pane::empty();
    pane.id = id;
    // SAFETY: the stack probe is initialized with the comparison key and is only read during lookup.
    unsafe { window_pane_tree_find(&raw mut pane) }
}
unsafe fn window_pane_create(
    window_pointer: *mut window,
    sx: u32,
    sy: u32,
    history_limit: u32,
) -> *mut window_pane {
    let mut host: [c_char; 65] = [0; 65];
    let model = (*window_pointer)
        .model
        .expect("registered window must have a model owner");
    let mut root = Box::new(window_pane::empty());
    let pane_pointer = Box::as_mut(&mut root) as *mut window_pane;
    (*pane_pointer).model = Some(model);
    (*pane_pointer).references = 1;
    {
        let pane = &mut *pane_pointer;
        let window = &*window_pointer;
        pane.set_window(window);
    }
    let id = next_window_pane_id;
    // Wraps like C: pane ids are a `u32` counter.
    next_window_pane_id = next_window_pane_id.wrapping_add(1);
    (*pane_pointer).id = PaneId::new(id);
    let key = model.with_registry(|registry| registry.try_insert_pane(root));
    let key = match key {
        Ok(key) => key,
        Err(_) => crate::fatalx!("failed to register pane"),
    };
    (*pane_pointer).key = Some(key);
    (*pane_pointer).resize_deadline_order = Some(allocate_owner_deadline_order(model));
    (*pane_pointer).sync_deadline_order = Some(allocate_owner_deadline_order(model));
    (*pane_pointer).scrollbar_deadline_order = Some(allocate_owner_deadline_order(model));
    window_pane_tree_insert(pane_pointer);
    (*pane_pointer).options = options_create(Some(OptionParent::PaneWindow {
        model,
        pane: key,
    }));
    (*pane_pointer).flags = PaneFlags::STYLECHANGED;
    (*pane_pointer).cmd_status = -1;
    (*pane_pointer)
        .resize_queue
        .tqh_first = ptr::null_mut();
    (*pane_pointer)
        .resize_queue
        .tqh_last = &raw mut (*pane_pointer)
        .resize_queue
        .tqh_first;
    (*pane_pointer).sx = sx;
    (*pane_pointer).sy = sy;
    (*pane_pointer).control_bg = None;
    (*pane_pointer).control_fg = None;
    (*pane_pointer).scrollbar_style = pane_scrollbar_style(model, (*pane_pointer).options);
    (*pane_pointer)
        .palette
        .update_from_options((*pane_pointer).options);
    // screen_init writes a fresh value rather than replacing the initialized default.
    ptr::drop_in_place(&raw mut (*pane_pointer).base);
    screen_init(&raw mut (*pane_pointer).base, sx, sy, history_limit);
    (*pane_pointer).screen = &raw mut (*pane_pointer).base;
    window_pane_default_cursor(pane_pointer);
    ptr::drop_in_place(&raw mut (*pane_pointer).status_screen);
    screen_init(&raw mut (*pane_pointer).status_screen, 1, 1, 0);
    style_ranges_init(
        &raw mut (*pane_pointer)
            .border_status_line
            .ranges,
    );
    if gethostname(&raw mut host as *mut c_char, size_of::<[c_char; 65]>()) == 0 {
        screen_set_title(&raw mut (*pane_pointer).base, &raw mut host as *mut c_char, false);
    }
    pane_pointer
}
pub unsafe fn window_pane_wait_finish(pane_pointer: *mut window_pane) {
    let item = (*pane_pointer).wait_item;
    let mut retval = 0;
    if item.is_null() {
        return;
    }
    (*pane_pointer).wait_item = ptr::null_mut();
    if (*pane_pointer)
        .flags
        .contains(PaneFlags::STATUSREADY)
    {
        if (*pane_pointer).status & 0x7f == 0 {
            retval = ((*pane_pointer).status & 0xff00) >> 8;
        } else if (((*pane_pointer).status & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
            retval = ((*pane_pointer).status & 0x7f) + 128;
        }
    }
    let client_pointer = cmdq_get_client(item);
    if !client_pointer.is_null()
        && (*client_pointer)
            .session
            .is_null()
    {
        (*client_pointer).retval = retval;
    }
    cmdq_continue(item);
}
unsafe fn window_pane_free_modes(pane_pointer: *mut window_pane) {
    while !(*pane_pointer)
        .modes
        .is_empty()
    {
        let mode_entry = (*pane_pointer)
            .modes
            .remove(0);
        release_mode_entry(mode_entry);
    }
    (*pane_pointer).screen = &raw mut (*pane_pointer).base;
}
pub(crate) unsafe fn window_pane_handle_scrollbar_due(pane_pointer: *mut window_pane, due: DueDeadline) {
    let Some(key) = (*pane_pointer).key else {
        return;
    };
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneScrollbar {
        return;
    }
    (*pane_pointer).sb_auto_hover = 0;
    window_pane_scrollbar_hide(pane_pointer);
}
unsafe fn window_pane_scrollbar_auto_hide(pane_pointer: *mut window_pane) -> i32 {
    let pane = &*pane_pointer;
    let window = &*pane.window();
    (window.sb == PANE_SCROLLBARS_MODAL || window.sb == PANE_SCROLLBARS_AUTOHIDE) as i32
}
pub unsafe fn window_pane_scrollbar_overlay_visible(pane_pointer: *mut window_pane) -> i32 {
    (window_pane_scrollbar_overlay(pane_pointer) != 0 && window_pane_scrollbar_visible(pane_pointer) != 0) as i32
}
pub unsafe fn window_pane_scrollbar_redraw(pane_pointer: *mut window_pane) {
    if window_pane_scrollbar_visible(pane_pointer) == 0 {
        return;
    }
    if window_pane_scrollbar_overlay_visible(pane_pointer) != 0 {
        (*pane_pointer)
            .flags
            .insert(PaneFlags::REDRAW);
        return;
    }
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAWSCROLLBAR);
}
unsafe fn window_pane_scrollbar_redraw_visibility(pane_pointer: *mut window_pane) {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    redraw_invalidate_scene(window_pointer);
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAW);
    server_redraw_window(window_pointer);
}
unsafe fn window_pane_destroy(pane_pointer: *mut window_pane) {
    window_pane_wait_finish(pane_pointer);
    spawn_editor_finish(&mut *pane_pointer);
    window_pane_tree_remove(pane_pointer);
    (*pane_pointer)
        .flags
        .insert(PaneFlags::DESTROYED);
    // Parent-facing callbacks and timers must finish while the window is alive.
    window_pane_prepare_destroy(pane_pointer);
    match window_pane_request_final_free(pane_pointer) {
        PaneLifecycleResult::Ready => window_pane_finish_destroy(pane_pointer),
        PaneLifecycleResult::Pending | PaneLifecycleResult::Busy => {}
    }
}

unsafe fn window_pane_prepare_destroy(pane_pointer: *mut window_pane) {
    window_pane_clear_prompt(pane_pointer);
    window_pane_free_modes(pane_pointer);
    screen_write_clear_dirty(pane_pointer);
    drop(
        (*pane_pointer)
            .ictx
            .take(),
    );
    let model = (*pane_pointer)
        .model
        .expect("registered pane has no model handle");
    let key = (*pane_pointer)
        .key
        .expect("registered pane has no model key");
    model.remove_deadline_owner(DeadlineOwner::Pane(key));
    window_pane_clear_resizes(pane_pointer, ptr::null_mut());
}

unsafe fn window_pane_finish_destroy(pane_pointer: *mut window_pane) {
    window_pane_remove_ref(pane_pointer, c"window_pane_destroy".as_ptr());
}
unsafe fn window_pane_free(pane_pointer: *mut window_pane) {
    let model = (*pane_pointer)
        .model
        .expect("registered pane must have a model owner");
    let key = (*pane_pointer)
        .key
        .expect("registered pane must have a key");
    let parent = (*pane_pointer).window;
    crate::log_debug!(
        "pane %{} freed ({} references)",
        (*pane_pointer)
            .id
            .get(),
        (*pane_pointer).references,
    );
    screen_free(&raw mut (*pane_pointer).status_screen);
    screen_free(&raw mut (*pane_pointer).base);
    free(
        (*pane_pointer)
            .r
            .ranges as *mut c_void,
    );
    options_free((*pane_pointer).options);
    style_ranges_free(
        &raw mut (*pane_pointer)
            .border_status_line
            .ranges,
    );
    free(
        (*pane_pointer)
            .border_status_line
            .expanded as *mut c_void,
    );
    let root = model.with_registry(|registry| registry.remove_pane(key));
    let Some(root) = root else {
        crate::fatalx!("failed to remove pane root");
    };
    if !ptr::eq(Box::as_ref(&root) as *const window_pane, pane_pointer.cast_const()) {
        crate::fatalx!("pane root pointer mismatch");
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
                Err(_) => crate::fatalx!("failed to remove window root"),
            }
        }
    }
}
/// Native endpoint of the pane PTY, if the pane has one.
pub(crate) unsafe fn window_pane_endpoint<'a>(pane_pointer: *mut window_pane) -> Option<&'a mut NativeEndpoint> {
    let endpoint = (*pane_pointer)
        .endpoint
        .get();
    if endpoint.is_null() { None } else { Some(&mut *endpoint) }
}

/// Raw descriptor borrowed from the pane endpoint; absence replaces the old -1 sentinel.
pub(crate) unsafe fn window_pane_fd(pane_pointer: *mut window_pane) -> Option<i32> {
    let endpoint = window_pane_endpoint(pane_pointer)?;
    let descriptor = endpoint.descriptor()?;
    Some(descriptor.as_raw_fd())
}

pub(crate) unsafe fn window_pane_pipe_endpoint<'a>(
    pane_pointer: *mut window_pane,
) -> Option<&'a mut NativeEndpoint> {
    let endpoint = (*pane_pointer)
        .pipe_endpoint
        .get();
    if endpoint.is_null() { None } else { Some(&mut *endpoint) }
}

/// Raw descriptor borrowed from the pane's pipe endpoint.
pub(crate) unsafe fn window_pane_pipe_fd(pane_pointer: *mut window_pane) -> Option<i32> {
    let endpoint = window_pane_pipe_endpoint(pane_pointer)?;
    let descriptor = endpoint.descriptor()?;
    Some(descriptor.as_raw_fd())
}

/// Pointer passed to the remaining C-shaped parser interfaces, owned by the pane.
pub(crate) unsafe fn window_pane_parser(pane_pointer: *mut window_pane) -> *mut InputParser {
    match (*pane_pointer)
        .ictx
        .as_deref_mut()
    {
        Some(parser) => parser,
        None => ptr::null_mut(),
    }
}

/// Bytes read from the PTY and not yet drained by the minimum consumer
/// (upstream: EVBUFFER_LENGTH of the pane bufferevent input).
pub(crate) unsafe fn window_pane_input_len(pane_pointer: *mut window_pane) -> usize {
    match window_pane_endpoint(pane_pointer) {
        Some(endpoint) => endpoint
            .ingress
            .len(),
        None => 0,
    }
}

pub(crate) unsafe fn window_pane_drain_input(pane_pointer: *mut window_pane, length: usize) {
    if let Some(endpoint) = window_pane_endpoint(pane_pointer) {
        let length = length.min(
            endpoint
                .ingress
                .len(),
        );
        endpoint
            .ingress
            .drain(..length);
    }
}

pub(crate) unsafe fn window_pane_set_read_enabled(pane_pointer: *mut window_pane, enabled: bool) {
    if let Some(endpoint) = window_pane_endpoint(pane_pointer) {
        endpoint.set_read_enabled(enabled);
    }
}

/// Queue bytes for the pane PTY (upstream: bufferevent_write(wp->event)).
pub unsafe fn window_pane_write(pane_pointer: *mut window_pane, bytes: &[u8]) {
    if let Some(endpoint) = window_pane_endpoint(pane_pointer) {
        endpoint.write(bytes);
    }
}

pub(crate) unsafe fn window_pane_write_raw(pane_pointer: *mut window_pane, data: *const c_void, length: usize) {
    if length != 0 && !data.is_null() {
        window_pane_write(pane_pointer, std::slice::from_raw_parts(data.cast::<u8>(), length));
    }
}

/// Bytes queued for the pipe-pane child but not yet written.
pub(crate) unsafe fn window_pane_pipe_queue(pane_pointer: *mut window_pane) -> usize {
    match window_pane_pipe_endpoint(pane_pointer) {
        Some(endpoint) => endpoint.pending_write_bytes(),
        None => 0,
    }
}

/// One quantum of PTY output arrived: fan out to the pipe, control clients and
/// the display, then close the read gate until the minimum consumer offset is
/// recomputed (upstream window_pane_read_callback + bufferevent_disable).
unsafe fn window_pane_read_turn(pane_pointer: *mut window_pane) {
    let pipe_offset = &raw mut (*pane_pointer).pipe_offset;
    if window_pane_pipe_fd(pane_pointer).is_some() {
        let mut new_size = 0;
        let new_data = window_pane_get_new_data(pane_pointer, pipe_offset, &raw mut new_size).cast::<u8>();
        if new_size > 0 {
            #[cfg(soma_internal_resource_probe)]
            let probe_pipe_before = window_pane_pipe_queue(pane_pointer);
            if let Some(pipe) = window_pane_pipe_endpoint(pane_pointer) {
                pipe.write(std::slice::from_raw_parts(new_data, new_size));
            }
            #[cfg(soma_internal_resource_probe)]
            crate::runtime::probe::observe_pipe_enqueue(
                (*pane_pointer)
                    .id
                    .get(),
                new_size,
                probe_pipe_before,
                window_pane_pipe_queue(pane_pointer),
            );
            window_pane_update_used_data(pane_pointer, pipe_offset, new_size);
        }
    }
    crate::log_debug!(
        "%{} has {} bytes",
        (*pane_pointer)
            .id
            .get(),
        window_pane_input_len(pane_pointer),
    );
    let mut client_pointer = server_clients.tqh_first;
    while !client_pointer.is_null() {
        if !(*client_pointer)
            .session
            .is_null()
            && (*client_pointer).flags & CLIENT_CONTROL as u64 != 0
        {
            control_write_output(client_pointer, pane_pointer);
        }
        client_pointer = (*client_pointer)
            .entry
            .tqe_next;
    }
    input_parse_pane(pane_pointer);
    window_pane_set_read_enabled(pane_pointer, false);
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
    for pane_pointer in panes {
        if let Some(endpoint) = window_pane_endpoint(pane_pointer)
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
                    window_pane_read_turn(pane_pointer);
                }
                EndpointEvent::WriteProgress {
                    ..
                } => {}
                EndpointEvent::Terminal {
                    ..
                } => {
                    crate::log_debug!(
                        "%{} error",
                        (*pane_pointer)
                            .id
                            .get()
                    );
                    (*pane_pointer)
                        .flags
                        .insert(PaneFlags::EXITED);
                    if window_pane_destroy_ready(pane_pointer) != 0 {
                        server_destroy_pane(pane_pointer, 1);
                    }
                }
            }
            return true;
        }
    }
    false
}

unsafe fn window_pane_request_final_free(pane_pointer: *mut window_pane) -> PaneLifecycleResult {
    let action = PaneCloseAction::FinalFree;
    let pane = &*pane_pointer;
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
    window_pane_enqueue_lifecycle(pane_pointer, action)
}

pub(crate) unsafe fn window_pane_request_server_destroy(
    pane_pointer: *mut window_pane,
    notify: bool,
) -> PaneLifecycleResult {
    let action = PaneCloseAction::ServerDestroy {
        notify,
    };
    let pane = &*pane_pointer;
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
    window_pane_enqueue_lifecycle(pane_pointer, action)
}

pub(crate) unsafe fn window_pane_request_respawn(
    pane_pointer: *mut window_pane,
    request: OwnedRespawnRequest,
) -> PaneLifecycleResult {
    let action = PaneCloseAction::Respawn(request);
    let pane = &*pane_pointer;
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
    window_pane_enqueue_lifecycle(pane_pointer, action)
}

pub(crate) unsafe fn window_pane_request_pipe_close(pane_pointer: *mut window_pane) -> PaneLifecycleResult {
    if (*pane_pointer)
        .pending_lifecycle
        .is_some()
    {
        return PaneLifecycleResult::Pending;
    }
    window_pane_enqueue_lifecycle(pane_pointer, PaneCloseAction::PipeClose)
}

pub(crate) unsafe fn window_pane_request_pipe_command(
    pane_pointer: *mut window_pane,
    request: OwnedPipePaneRequest,
) -> PaneLifecycleResult {
    let action = PaneCloseAction::PipeCommand(request);
    let pane = &*pane_pointer;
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
    window_pane_enqueue_lifecycle(pane_pointer, action)
}

pub(crate) unsafe fn window_pane_respawn_needs_close(pane_pointer: *mut window_pane) -> bool {
    let pane = &*pane_pointer;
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

pub(crate) unsafe fn window_respawn_needs_close(window_pointer: *mut window) -> bool {
    if !(*window_pointer)
        .pending_lifecycle
        .is_null()
    {
        return true;
    }
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if (*pane_pointer)
            .pending_lifecycle
            .is_some()
            || !(*pane_pointer)
                .endpoint
                .get()
                .is_null()
            || !(*pane_pointer)
                .pipe_endpoint
                .get()
                .is_null()
        {
            return true;
        }
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    false
}

unsafe fn window_pane_enqueue_lifecycle(
    pane_pointer: *mut window_pane,
    action: PaneCloseAction,
) -> PaneLifecycleResult {
    if let Some(pending) = (*pane_pointer)
        .pending_lifecycle
        .as_mut()
    {
        pending
            .queued
            .push_back(action);
        return PaneLifecycleResult::Pending;
    }
    let close = action.close_set(pane_pointer);
    (*pane_pointer).pending_lifecycle = Some(crate::platform::opaque::OpaqueBox::new(PanePendingLifecycle {
        pane: (*pane_pointer)
            .key
            .expect("registered pane must have a key"),
        close: Some(close),
        action: Some(action),
        queued: VecDeque::new(),
    }));
    PaneLifecycleResult::Pending
}

pub(crate) unsafe fn window_request_respawn(window_pointer: *mut window, request: OwnedRespawnRequest) {
    if let Some(pending) = window_pending_lifecycle(window_pointer) {
        pending
            .queued
            .push_back(WindowQueuedAction::Respawn(request));
        return;
    }
    window_add_ref(window_pointer, c"window lifecycle".as_ptr());
    (*window_pointer).pending_lifecycle = Box::into_raw(Box::new(WindowPendingLifecycle {
        window: (*window_pointer)
            .key
            .expect("registered window must have a key"),
        close: None,
        respawn: Some(request),
        queued: VecDeque::new(),
    }))
    .cast();
}

unsafe fn window_pane_finish_close_set(pane_pointer: *mut window_pane, close: PaneCloseSet) {
    if !close
        .pane
        .is_null()
    {
        if (*pane_pointer)
            .endpoint
            .get()
            == close.pane
        {
            (*pane_pointer).endpoint = EndpointHandle::NULL;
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
            (*pane_pointer)
                .id
                .get(),
            window_pane_pipe_queue(pane_pointer),
        );
        if (*pane_pointer)
            .pipe_endpoint
            .get()
            == close.pipe
        {
            (*pane_pointer).pipe_endpoint = EndpointHandle::NULL;
        }
        drop(Box::from_raw(close.pipe));
    }
}

unsafe fn window_pane_lifecycle_step(
    pane_pointer: *mut window_pane,
    io: &mut IoContext<'_>,
) -> Option<PaneLifecycleCompletion> {
    let Some(pending) = (*pane_pointer)
        .pending_lifecycle
        .as_mut()
    else {
        return None;
    };
    if (*pane_pointer).key != Some(pending.pane) {
        crate::fatalx!("pane lifecycle key mismatch");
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
        pane: pane_pointer,
        key: pending.pane,
        close,
        release_endpoints,
        close_succeeded,
        action,
    })
}

unsafe fn window_close_set(window_pointer: *mut window) -> WindowCloseSet {
    let mut owners = Vec::new();
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        owners.push(WindowCloseOwner {
            pane: (*pane_pointer)
                .key
                .expect("registered pane must have a key"),
            close: PaneCloseSet::from_owner(pane_pointer),
        });
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    WindowCloseSet {
        owners,
        started: false,
    }
}

unsafe fn window_finish_close_set(window_pointer: *mut window, close: WindowCloseSet) {
    let model = (*window_pointer)
        .model
        .expect("registered window must have a model owner");
    for owner in close.owners {
        let pane_pointer = model.with_registry(|registry| {
            let pane = registry.pane_mut(owner.pane)?;
            Some(pane as *mut window_pane)
        });
        if let Some(pane_pointer) = pane_pointer {
            window_pane_finish_close_set(pane_pointer, owner.close);
        }
    }
}

unsafe fn window_has_pending_pane_lifecycle(window_pointer: *mut window) -> bool {
    let mut pane_pointer = window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if (*pane_pointer)
            .pending_lifecycle
            .is_some()
        {
            return true;
        }
        pane_pointer = window_pane_next(window_pointer, pane_pointer);
    }
    false
}

unsafe fn window_advance_lifecycle(window_pointer: *mut window, io: &mut IoContext<'_>) {
    loop {
        let next = match window_pending_lifecycle(window_pointer) {
            Some(pending) => pending
                .queued
                .pop_front(),
            None => None,
        };
        match next {
            Some(WindowQueuedAction::Respawn(request)) => {
                let pending = window_pending_lifecycle(window_pointer)
                    .expect("window lifecycle disappeared while advancing");
                pending.respawn = Some(request);
                pending.close = None;
                return;
            }
            Some(WindowQueuedAction::Pane {
                pane,
                action,
            }) => {
                let model = (*window_pointer)
                    .model
                    .expect("registered window must have a model owner");
                let pane_pointer = model.with_registry(|registry| {
                    let pane = registry.pane_mut(pane)?;
                    Some(pane as *mut window_pane)
                });
                if let Some(pane_pointer) = pane_pointer {
                    let _ = window_pane_enqueue_lifecycle(pane_pointer, action);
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
                window_clear_pending_lifecycle(window_pointer);
                return;
            }
        }
    }
}

unsafe fn window_respawn_lifecycle_step(window_pointer: *mut window, io: &mut IoContext<'_>) {
    let Some(pending) = window_pending_lifecycle(window_pointer) else {
        return;
    };
    if (*window_pointer).key != Some(pending.window) {
        crate::fatalx!("window lifecycle key mismatch");
    }
    if pending
        .respawn
        .is_none()
        || window_has_pending_pane_lifecycle(window_pointer)
    {
        return;
    }
    if pending
        .close
        .is_none()
    {
        pending.close = Some(window_close_set(window_pointer));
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
    window_finish_close_set(window_pointer, close);
    let _ = commit_respawn_request(request, io);
    window_advance_lifecycle(window_pointer, io);
}

unsafe fn window_pane_advance_lifecycle(pane_pointer: *mut window_pane) {
    let next = match (*pane_pointer)
        .pending_lifecycle
        .as_mut()
    {
        Some(pending) => pending
            .queued
            .pop_front(),
        None => None,
    };
    if let Some(action) = next {
        let close = action.close_set(pane_pointer);
        let pending = (*pane_pointer)
            .pending_lifecycle
            .as_mut()
            .expect("pane lifecycle disappeared while advancing");
        pending.close = Some(close);
        pending.action = Some(action);
    } else {
        (*pane_pointer).pending_lifecycle = None;
    }
}

unsafe fn window_pane_finish_destroyed_lifecycle(pane_pointer: *mut window_pane, io: &mut IoContext<'_>) {
    let pending = (*pane_pointer)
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
    window_pane_finish_destroy(pane_pointer);
}

unsafe fn window_pane_lifecycle_still_owned(
    model: ModelHandle,
    key: PaneKey,
    pane_pointer: *mut window_pane,
) -> bool {
    model.with_registry(|registry| match registry.pane(key) {
        Some(pane) => ptr::eq(ptr::from_ref(pane), pane_pointer.cast_const()),
        None => false,
    })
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
    for pane_pointer in panes {
        let pane = &*pane_pointer;
        let window_pointer = pane.window();
        let window_ready = window_pointer.is_null()
            || (*window_pointer)
                .pending_lifecycle
                .is_null();
        let should_open = !pane
            .flags
            .contains(PaneFlags::DESTROYED)
            && pane
                .pending_lifecycle
                .is_none()
            && window_ready;
        if should_open {
            if let Some(endpoint) = window_pane_endpoint(pane_pointer) {
                endpoint.open(io);
            }
            if let Some(endpoint) = window_pane_pipe_endpoint(pane_pointer) {
                endpoint.open(io);
            }
        }
        if let Some(completion) = window_pane_lifecycle_step(pane_pointer, io) {
            completed.push(completion);
        }
    }
    for completion in completed {
        let still_owned = window_pane_lifecycle_still_owned(model, completion.key, completion.pane);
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
        let still_owned = window_pane_lifecycle_still_owned(model, completion.key, completion.pane);
        if still_owned && destroyed {
            window_pane_finish_destroyed_lifecycle(completion.pane, io);
        } else if still_owned {
            window_pane_advance_lifecycle(completion.pane);
        }
    }
}

pub unsafe fn window_pane_set_event(pane_pointer: *mut window_pane, descriptor: Option<OwnedFd>) {
    // Empty panes have parser state but no descriptor or endpoint.
    if let Some(descriptor) = descriptor {
        (*pane_pointer).endpoint = EndpointHandle::new(NativeEndpoint::create(
            descriptor,
            ModelLink::Pane((*pane_pointer).id),
            true,
            true,
        ));
    }
    (*pane_pointer).ictx = Some(Box::from_raw(input_init(
        (*pane_pointer)
            .model
            .expect("registered pane has no model handle"),
        pane_pointer,
        &raw mut (*pane_pointer).palette,
        ptr::null_mut(),
    )));
}
pub unsafe fn window_pane_clear_resizes(pane_pointer: *mut window_pane, except: *mut window_pane_resize) {
    let mut resize_pointer = (*pane_pointer)
        .resize_queue
        .tqh_first;
    while !resize_pointer.is_null() {
        let next_resize_pointer = (*resize_pointer)
            .entry
            .tqe_next;
        if resize_pointer != except {
            let resize = &mut *resize_pointer;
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
                let pane = &mut *pane_pointer;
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
            free(resize_pointer as *mut c_void);
        }
        resize_pointer = next_resize_pointer;
    }
}
pub unsafe fn window_pane_resize(pane_pointer: *mut window_pane, width: u32, height: u32) {
    let mut target = cmd_find_state::default();
    if width == (*pane_pointer).sx && height == (*pane_pointer).sy {
        return;
    }
    screen_write_stop_sync(pane_pointer);
    let resize_pointer = xmalloc(size_of::<window_pane_resize>()) as *mut window_pane_resize;
    (*resize_pointer).sx = width;
    (*resize_pointer).sy = height;
    (*resize_pointer).osx = (*pane_pointer).sx;
    (*resize_pointer).osy = (*pane_pointer).sy;
    (*resize_pointer)
        .entry
        .tqe_next = ptr::null_mut();
    (*resize_pointer)
        .entry
        .tqe_prev = (*pane_pointer)
        .resize_queue
        .tqh_last;
    *(*pane_pointer)
        .resize_queue
        .tqh_last = resize_pointer;
    (*pane_pointer)
        .resize_queue
        .tqh_last = &raw mut (*resize_pointer)
        .entry
        .tqe_next;
    (*pane_pointer).sx = width;
    (*pane_pointer).sy = height;
    crate::log_debug!(
        "window_pane_resize: %{} resize {}x{}",
        (*pane_pointer)
            .id
            .get(),
        width,
        height,
    );
    screen_resize(
        &raw mut (*pane_pointer).base,
        width,
        height,
        (*pane_pointer)
            .base
            .saved_grid
            .is_none(),
    );
    let mode_entry = (*pane_pointer).current_mode();
    if !mode_entry.is_null() {
        window_mode_call(mode_entry, |mode| mode.resize(mode_entry, width, height));
    }
    let payload = event_payload_create();
    cmd_find_from_pane(&mut target, pane_pointer, FindFlags::empty());
    event_payload_set_target(payload, &target);
    // SAFETY: the payload is newly created and remains exclusively owned until events_fire consumes it.
    let payload_ref = &mut *payload;
    payload_ref.set_pane(b"pane", &mut *pane_pointer);
    let pane = &*pane_pointer;
    payload_ref.set_window(b"window", &*pane.window());
    payload_ref.set_uint(b"width", width);
    payload_ref.set_uint(b"height", height);
    payload_ref.set_uint(b"old_width", (*resize_pointer).osx);
    payload_ref.set_uint(b"old_height", (*resize_pointer).osy);
    events_fire(c"pane-resized".as_ptr(), payload);
}
pub unsafe fn window_pane_set_mode(
    pane_pointer: *mut window_pane,
    source_pane_pointer: *mut window_pane,
    mode_pointer: *const WindowModeDescriptor,
    item: *mut cmdq_item,
    target: *const cmd_find_state,
    args: *mut Args,
) -> i32 {
    let descriptor = &*mode_pointer;
    let window_pointer = (&*pane_pointer).window();
    let name = descriptor
        .name
        .as_ptr();
    if !(*pane_pointer)
        .modes
        .is_empty()
    {
        let current_entry = &*(*pane_pointer).current_mode();
        if ptr::eq(current_entry.mode, descriptor) {
            return 1;
        }
        let current_descriptor = current_entry.mode;
        if current_descriptor.flags & WINDOW_MODE_NO_STACK != 0 {
            window_pane_reset_mode(pane_pointer);
        }
    }
    let previous_name = match (*pane_pointer)
        .modes
        .first()
    {
        Some(&entry) => (*entry)
            .mode
            .name
            .as_ptr(),
        None => ptr::null(),
    };
    let existing = (*pane_pointer)
        .modes
        .iter()
        .position(|&entry| ptr::eq((*entry).mode, descriptor));
    let mode_entry = if let Some(index) = existing {
        let entry = (*pane_pointer)
            .modes
            .remove(index);
        (*pane_pointer)
            .modes
            .insert(0, entry);
        entry
    } else {
        let entry = new_mode_entry(&*pane_pointer, source_pane_pointer.as_ref(), descriptor);
        let model = (*pane_pointer)
            .model
            .expect("mode pane must have a core owner");
        (*entry).instance = Some(match model.allocate_mode_instance() {
            Ok(instance) => instance,
            Err(_) => crate::fatalx!("mode identity exhausted"),
        });
        (*pane_pointer)
            .modes
            .insert(0, entry);
        let (state, screen) = ((*entry)
            .mode
            .init)(entry, item, target, args);
        (*entry).screen = screen;
        (*entry).state = Some(state);
        if (*entry)
            .screen
            .is_null()
        {
            let index = (*pane_pointer)
                .modes
                .iter()
                .position(|&candidate| candidate == entry)
                .expect("initializing mode remains in the stack");
            (*pane_pointer)
                .modes
                .remove(index);
            drop(Box::from_raw(entry));
            return 1;
        }
        entry
    };
    (*mode_entry).kill = if args.is_null() {
        0
    } else {
        (&*args).flag_count(b'k') as i32
    };
    (*pane_pointer).screen = (*mode_entry).screen;
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::CHANGED);
    layout_fix_panes(&mut *window_pointer, None);
    server_redraw_window_borders(window_pointer);
    server_status_window(window_pointer);
    window_fire_pane_mode_changed(c"pane-mode-entered".as_ptr(), pane_pointer, previous_name, name, 1);
    window_fire_pane_mode_changed(c"pane-mode-changed".as_ptr(), pane_pointer, previous_name, name, 1);
    0
}
pub unsafe fn window_pane_reset_mode(pane_pointer: *mut window_pane) {
    if (*pane_pointer)
        .modes
        .is_empty()
    {
        return;
    }

    let entry = (*pane_pointer)
        .modes
        .remove(0);
    let exited_name = (*entry)
        .mode
        .name
        .as_ptr();
    let kill = (*entry).kill;

    // Mode teardown is semantic and must happen before the next mode is resized.
    release_mode_entry(entry);

    let next_entry = (&*pane_pointer).current_mode();
    if next_entry.is_null() {
        (*pane_pointer)
            .flags
            .remove(PaneFlags::UNSEENCHANGES);
        crate::log_debug!("window_pane_reset_mode: no next mode");
        (*pane_pointer).screen = &raw mut (*pane_pointer).base;
    } else {
        crate::log_debug!(
            "window_pane_reset_mode: next mode is {}",
            LogBytes(
                (*next_entry)
                    .mode
                    .name
                    .to_bytes()
            ),
        );
        (*pane_pointer).screen = (*next_entry).screen;
        let width = (*pane_pointer).sx;
        let height = (*pane_pointer).sy;
        window_mode_call(next_entry, |mode| mode.resize(next_entry, width, height));
    }

    // A resize callback may remove itself, so resolve the final stack top again.
    let current_entry = (&*pane_pointer).current_mode();
    let current_name = if current_entry.is_null() {
        ptr::null()
    } else {
        (*current_entry)
            .mode
            .name
            .as_ptr()
    };
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::CHANGED);
    let window_pointer = (&*pane_pointer).window();
    layout_fix_panes(&mut *window_pointer, None);
    server_redraw_window_borders(window_pointer);
    server_status_window(window_pointer);
    window_fire_pane_mode_changed(c"pane-mode-exited".as_ptr(), pane_pointer, exited_name, current_name, 0);
    window_fire_pane_mode_changed(c"pane-mode-changed".as_ptr(), pane_pointer, exited_name, current_name, 0);
    if kill != 0 {
        server_kill_pane(pane_pointer);
    }
}
pub unsafe fn window_pane_reset_mode_all(pane_pointer: *mut window_pane) {
    while !(*pane_pointer)
        .modes
        .is_empty()
    {
        window_pane_reset_mode(pane_pointer);
    }
}
unsafe fn window_pane_prompt_free_callback(
    prompt_data_pointer: *mut window_pane_prompt,
    on_free: Option<Box<dyn FnOnce()>>,
) {
    let pane_pointer = window_pane_find_by_id(PaneId::new((*prompt_data_pointer).wp_id));
    if !pane_pointer.is_null() {
        let owns_prompt_data = match (*pane_pointer)
            .prompt_data
            .as_deref()
        {
            Some(prompt_data) => ptr::eq(prompt_data, prompt_data_pointer),
            None => false,
        };
        if owns_prompt_data {
            let prompt_data = (*pane_pointer)
                .prompt_data
                .take()
                .expect("pane prompt data disappeared");
            let _ = Box::into_raw(prompt_data);
        }
    }
    if let Some(on_free) = on_free {
        on_free();
    }
    drop(Box::from_raw(prompt_data_pointer));
}
/// Keeps the pane prompt's callback and teardown tied to the prompt lifetime.
pub unsafe fn window_pane_set_prompt(
    pane_pointer: *mut window_pane,
    client_pointer: *mut client,
    target: *const cmd_find_state,
    message: *const c_char,
    input: *const c_char,
    mut input_callback: status_prompt_input_cb,
    on_free: Option<Box<dyn FnOnce()>>,
    flags: i32,
    prompt_kind: prompt_type,
) {
    let session_pointer = if client_pointer.is_null() {
        ptr::null_mut()
    } else {
        (*client_pointer).session
    };
    let mut create_data = prompt_create_data {
        core: (*pane_pointer)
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
    window_pane_clear_prompt(pane_pointer);
    let mut data = Box::new(window_pane_prompt {
        wp_id: (*pane_pointer)
            .id
            .get(),
        c: client_pointer,
        r#type: prompt_kind,
    });
    let prompt_data_pointer = data.as_mut() as *mut window_pane_prompt;
    prompt_set_options(&raw mut create_data, session_pointer);
    create_data.fs = target;
    create_data.prompt = message;
    create_data.input = input;
    create_data.r#type = prompt_kind;
    create_data.flags = flags;
    create_data.callbacks = Some(PromptCallbacks {
        input: Box::new(move |input, key| input_callback((*prompt_data_pointer).c, input, key)),
        on_free: Some(Box::new(move || window_pane_prompt_free_callback(prompt_data_pointer, on_free))),
    });
    (*pane_pointer).prompt = Some(Box::from_raw(prompt_create(&mut create_data)));
    (*pane_pointer).prompt_data = Some(data);
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAW);
    prompt_incremental_start((*pane_pointer).prompt_ptr());
    window_fire_pane_prompt(c"pane-prompt-opened".as_ptr(), pane_pointer, prompt_kind);
}
pub unsafe fn window_pane_clear_prompt(pane_pointer: *mut window_pane) {
    let Some(prompt) = (*pane_pointer)
        .prompt
        .take()
    else {
        return;
    };
    let prompt_kind = match (*pane_pointer)
        .prompt_data
        .as_ref()
    {
        Some(data) => data.r#type,
        None => prompt_type::PROMPT_TYPE_INVALID,
    };
    // The free callback may run after the pane leaves the public index.
    if let Some(data) = (*pane_pointer)
        .prompt_data
        .take()
    {
        let _ = Box::into_raw(data);
    }
    prompt_free(Box::into_raw(prompt));
    (*pane_pointer)
        .flags
        .insert(PaneFlags::REDRAW);
    if !(*pane_pointer)
        .flags
        .contains(PaneFlags::DESTROYED)
    {
        window_fire_pane_prompt(c"pane-prompt-closed".as_ptr(), pane_pointer, prompt_kind);
    }
}
pub unsafe fn window_pane_has_prompt(pane_pointer: *mut window_pane) -> i32 {
    (*pane_pointer)
        .prompt
        .is_some() as i32
}
pub unsafe fn window_pane_update_prompt(
    pane_pointer: *mut window_pane,
    message: *const c_char,
    input: *const c_char,
) {
    if (*pane_pointer)
        .prompt
        .is_some()
    {
        prompt_update((*pane_pointer).prompt_ptr(), message, input);
        (*pane_pointer)
            .flags
            .insert(PaneFlags::REDRAW);
    }
}
pub unsafe fn window_pane_prompt_key(
    mut pane_pointer: *mut window_pane,
    client_pointer: *mut client,
    key: Key,
    mouse: *mut MouseEvent,
) -> prompt_key_result {
    let prompt_pointer = (*pane_pointer).prompt_ptr();
    let prompt_data_pointer = match (*pane_pointer)
        .prompt_data
        .as_deref_mut()
    {
        Some(prompt_data) => prompt_data,
        None => ptr::null_mut(),
    };
    let pane_id = (*pane_pointer)
        .id
        .get();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut redraw = 0;
    if prompt_pointer.is_null() {
        return prompt_key_result::PROMPT_KEY_NOT_HANDLED;
    }
    if !prompt_data_pointer.is_null() {
        (*prompt_data_pointer).c = client_pointer;
    }
    let result = if key.is_mouse() {
        if mouse.is_null()
            || (*mouse).button & MOUSE_MASK_BUTTONS as u32 != MOUSE_BUTTON_1 as u32
            || (*mouse).button & MOUSE_MASK_DRAG as u32 != 0
            || (*mouse).button & MOUSE_MASK_BUTTONS as u32 == 3
            || cmd_mouse_at(pane_pointer, mouse, &raw mut x, &raw mut y, 0) != 0
        {
            prompt_key_result::PROMPT_KEY_NOT_HANDLED
        } else {
            let prompt_y = if !client_pointer.is_null() && status_at_line(client_pointer) == 0 {
                0
            } else {
                (*pane_pointer).sy - 1
            };
            if y == prompt_y {
                prompt_mouse(prompt_pointer, x, 0, (*pane_pointer).sx, &raw mut redraw)
            } else {
                prompt_key_result::PROMPT_KEY_NOT_HANDLED
            }
        }
    } else {
        prompt_key(prompt_pointer, key, &raw mut redraw)
    };
    pane_pointer = window_pane_find_by_id(PaneId::new(pane_id));
    if pane_pointer.is_null() {
        return result;
    }
    let owns_prompt_data = match (*pane_pointer)
        .prompt_data
        .as_deref_mut()
    {
        Some(prompt_data) => ptr::eq(prompt_data, prompt_data_pointer),
        None => false,
    };
    if !prompt_data_pointer.is_null() && owns_prompt_data {
        (*prompt_data_pointer).c = ptr::null_mut();
    }
    if ptr::addr_eq((*pane_pointer).prompt_ptr(), prompt_pointer)
        && (result.0 == prompt_key_result::PROMPT_KEY_CLOSE.0 || prompt_closed(prompt_pointer) != 0)
    {
        window_pane_clear_prompt(pane_pointer);
    }
    if redraw != 0 || !ptr::addr_eq((*pane_pointer).prompt_ptr(), prompt_pointer) {
        (*pane_pointer)
            .flags
            .insert(PaneFlags::REDRAW);
    }
    result
}
fn log_window_pane_input(operation: &str, bytes: &[u8]) {
    if !crate::app::log::log_enabled() {
        return;
    }
    let visible_length = match bytes
        .iter()
        .position(|&byte| byte == 0)
    {
        Some(position) => position,
        None => bytes.len(),
    };
    crate::log_debug!("{}: {}", operation, LogBytes(&bytes[..visible_length]),);
}
unsafe fn window_pane_copy_paste(pane_pointer: *mut window_pane, bytes: &[u8]) {
    let pane = &*pane_pointer;
    let window = pane.window();
    let mut candidate_pointer = window_pane_first(window);
    while !candidate_pointer.is_null() {
        // SAFETY: pane iteration keeps the candidate registered through this loop body.
        let candidate = &*candidate_pointer;
        if candidate_pointer != pane_pointer
            && candidate
                .modes
                .is_empty()
            && window_pane_fd(candidate_pointer).is_some()
            && !candidate
                .flags
                .contains(PaneFlags::INPUTOFF)
            && window_pane_is_visible(candidate_pointer) != 0
        {
            let options = &mut *candidate.options;
            if options.number(b"synchronize-panes") != 0 {
                log_window_pane_input("window_pane_copy_paste", bytes);
                window_pane_write(candidate_pointer, bytes);
            }
        }
        candidate_pointer = window_pane_next(window, candidate_pointer);
    }
}
unsafe fn window_pane_copy_key(pane_pointer: *mut window_pane, key: Key) {
    let pane = &*pane_pointer;
    let window = pane.window();
    let mut candidate_pointer = window_pane_first(window);
    while !candidate_pointer.is_null() {
        // SAFETY: pane iteration keeps the candidate registered through this loop body.
        let candidate = &*candidate_pointer;
        if candidate_pointer != pane_pointer
            && candidate
                .modes
                .is_empty()
            && window_pane_fd(candidate_pointer).is_some()
            && !candidate
                .flags
                .contains(PaneFlags::INPUTOFF)
            && window_pane_is_visible(candidate_pointer) != 0
        {
            let options = &mut *candidate.options;
            if options.number(b"synchronize-panes") != 0 {
                let _ = input_key_pane(candidate_pointer, key, None);
            }
        }
        candidate_pointer = window_pane_next(window, candidate_pointer);
    }
}
pub unsafe fn window_pane_paste(pane_pointer: *mut window_pane, key: Key, buffer: *const c_char, length: usize) {
    if !(*pane_pointer)
        .modes
        .is_empty()
    {
        return;
    }
    if window_pane_fd(pane_pointer).is_none()
        || (*pane_pointer)
            .flags
            .contains(PaneFlags::INPUTOFF)
    {
        return;
    }
    let pane = &*pane_pointer;
    let screen = &*pane.screen;
    if key.is_paste()
        && !screen
            .mode
            .contains(ScreenMode::BRACKET_PASTE)
    {
        return;
    }
    let bytes = if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(buffer.cast::<u8>(), length)
    };
    log_window_pane_input("window_pane_paste", bytes);
    window_pane_write(pane_pointer, bytes);
    let synchronize = (&mut *(*pane_pointer).options).number(b"synchronize-panes") != 0;
    if synchronize {
        window_pane_copy_paste(pane_pointer, bytes);
    }
}
pub unsafe fn window_pane_key(
    pane_pointer: *mut window_pane,
    client_pointer: *mut client,
    session_pointer: *mut session,
    winlink_pointer: *mut winlink,
    mut key: Key,
    mouse: *mut MouseEvent,
) -> i32 {
    if key.is_mouse() && mouse.is_null() {
        return -1;
    }
    let mode_entry = (*pane_pointer).current_mode();
    if !mode_entry.is_null() {
        if key.is_type(KeyType::MouseMove) {
            return 0;
        }
        if !client_pointer.is_null() {
            key = key.without_flags();
            window_mode_call(mode_entry, |mode| {
                mode.key(mode_entry, client_pointer, session_pointer, winlink_pointer, key, mouse)
            });
        }
        return 0;
    }
    if window_pane_fd(pane_pointer).is_none()
        || (*pane_pointer)
            .flags
            .contains(PaneFlags::INPUTOFF)
    {
        return 0;
    }
    if input_key_pane(pane_pointer, key, mouse.as_ref()).is_err() {
        return -1;
    }
    if key.is_mouse() {
        return 0;
    }
    let synchronize = (&mut *(*pane_pointer).options).number(b"synchronize-panes") != 0;
    if synchronize {
        window_pane_copy_key(pane_pointer, key);
    }
    0
}
pub unsafe fn window_pane_is_visible(pane_pointer: *mut window_pane) -> i32 {
    let pane = &*pane_pointer;
    let window = &*pane.window();
    if window.flags & WINDOW_ZOOMED == 0 {
        return 1;
    }
    pane.layout_cell()
        .is_some() as i32
}
pub unsafe fn window_pane_exited(pane_pointer: *mut window_pane) -> i32 {
    (window_pane_fd(pane_pointer).is_none()
        || (*pane_pointer)
            .flags
            .contains(PaneFlags::EXITED)) as i32
}
pub unsafe fn window_pane_search(
    pane_pointer: *mut window_pane,
    term: *const c_char,
    regex: i32,
    ignore_case: i32,
) -> u32 {
    let screen = &(*pane_pointer).base;
    let grid = &*screen.grid;
    let mut regex_state = regex_t {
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
    let mut flags = 0;
    let glob_pattern = if regex == 0 {
        if ignore_case != 0 {
            flags |= FNM_CASEFOLD;
        }
        let term_bytes = c_string_slice!(term);
        let mut pattern = Vec::with_capacity(term_bytes.len() + 2);
        pattern.push(b'*');
        pattern.extend_from_slice(term_bytes);
        pattern.push(b'*');
        Some(CString::new(pattern).expect("search term is a C string"))
    } else {
        if ignore_case != 0 {
            flags |= REG_ICASE;
        }
        if regcomp(&raw mut regex_state, term, flags | REG_EXTENDED) != 0 {
            return 0;
        }
        None
    };
    let pattern_pointer = match glob_pattern.as_ref() {
        Some(pattern) => pattern.as_ptr(),
        None => ptr::null(),
    };

    let mut i = 0;
    while i < grid.height {
        let line = grid_view_string_cells(screen.grid, 0, i, grid.width);
        let mut line_length = strlen(line);
        while line_length > 0 {
            let byte = *line.add(line_length - 1) as u8;
            let character_classes = *(*__ctype_b_loc()).add(byte as usize);
            if character_classes & C2Rust_Unnamed::_ISspace.0 as u16 == 0 {
                break;
            }
            *line.add(line_length - 1) = 0;
            line_length -= 1;
        }
        crate::log_debug!("window_pane_search: {}", LogBytes::new(c_string_slice!(line)),);
        let found = if regex == 0 {
            fnmatch(pattern_pointer, line, flags) == 0
        } else {
            regexec(&raw mut regex_state, line, 0, ptr::null_mut(), 0) == 0
        };
        free(line as *mut c_void);
        if found {
            break;
        }
        i += 1;
    }
    if regex != 0 {
        regfree(&raw mut regex_state);
    }
    if i == grid.height {
        return 0;
    }
    i + 1
}
fn pane_ranges_overlap(start: i32, end: i32, target_start: i32, target_end: i32) -> bool {
    start < target_start && end > target_end
        || start >= target_start && start <= target_end
        || end >= target_start && end <= target_end
}
fn window_pane_choose_best(candidates: &[&window_pane]) -> *mut window_pane {
    let Some((&first, rest)) = candidates.split_first() else {
        return ptr::null_mut();
    };
    let mut best = first;
    for &candidate in rest {
        if candidate.active_point > best.active_point {
            best = candidate;
        }
    }
    ptr::from_ref(best).cast_mut()
}
unsafe fn window_pane_full_size_geometry(pane_pointer: *mut window_pane) -> layout_geometry {
    let pane = &*pane_pointer;
    let window = &*pane.window();
    let scrollbar_width = if window_pane_scrollbar_reserve(pane_pointer) != 0 {
        (pane
            .scrollbar_style
            .scrollbar_width()
            + pane
                .scrollbar_style
                .scrollbar_pad()) as u32
    } else {
        0
    };
    let xoff = if window.sb_pos == PANE_SCROLLBARS_LEFT {
        pane.xoff - scrollbar_width as i32
    } else {
        pane.xoff
    };
    layout_geometry {
        sx: pane.sx + scrollbar_width,
        sy: pane.sy,
        xoff,
        yoff: pane.yoff,
    }
}
unsafe fn window_pane_full_size_offset(
    pane_pointer: *mut window_pane,
    x_offset: *mut i32,
    y_offset: *mut i32,
    width: *mut u32,
    height: *mut u32,
) {
    let geometry = window_pane_full_size_geometry(pane_pointer);
    *x_offset = geometry.xoff;
    *y_offset = geometry.yoff;
    *width = geometry.sx;
    *height = geometry.sy;
}
pub unsafe fn window_pane_find_up(pane_pointer: *mut window_pane) -> *mut window_pane {
    if pane_pointer.is_null() {
        return ptr::null_mut();
    }

    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let status = window_get_pane_status(window_pointer);
    let pane_geometry = window_pane_full_size_geometry(pane_pointer);
    let mut edge = pane_geometry.yoff;
    if status == PANE_STATUS_TOP {
        if edge == 1 {
            edge = window.sy as i32 + 1;
        }
    } else if status == PANE_STATUS_BOTTOM {
        if edge == 0 {
            edge = window.sy as i32;
        }
    } else if edge == 0 {
        edge = window.sy as i32 + 1;
    }
    let left = pane_geometry.xoff;
    let right = pane_geometry.xoff + pane_geometry.sx as i32;

    let mut candidates = Vec::new();
    let mut candidate_pointer = window_pane_first(window_pointer);
    while !candidate_pointer.is_null() {
        let geometry = window_pane_full_size_geometry(candidate_pointer);
        let end = geometry.xoff + geometry.sx as i32 - 1;
        let overlaps = pane_ranges_overlap(geometry.xoff, end, left, right);
        if candidate_pointer != pane_pointer && geometry.yoff + geometry.sy as i32 + 1 == edge && overlaps {
            candidates.push(&*candidate_pointer);
        }
        candidate_pointer = window_pane_next(window_pointer, candidate_pointer);
    }
    window_pane_choose_best(&candidates)
}
pub unsafe fn window_pane_find_down(pane_pointer: *mut window_pane) -> *mut window_pane {
    if pane_pointer.is_null() {
        return ptr::null_mut();
    }

    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let status = window_get_pane_status(window_pointer);
    let pane_geometry = window_pane_full_size_geometry(pane_pointer);
    let mut edge = pane_geometry.yoff + pane_geometry.sy as i32 + 1;
    if status == PANE_STATUS_TOP {
        if edge >= window.sy as i32 {
            edge = 1;
        }
    } else if status == PANE_STATUS_BOTTOM {
        if edge >= window.sy as i32 - 1 {
            edge = 0;
        }
    } else if edge >= window.sy as i32 {
        edge = 0;
    }
    let left = pane.xoff;
    let right = pane.xoff + pane.sx as i32;

    let mut candidates = Vec::new();
    let mut candidate_pointer = window_pane_first(window_pointer);
    while !candidate_pointer.is_null() {
        let geometry = window_pane_full_size_geometry(candidate_pointer);
        let end = geometry.xoff + geometry.sx as i32 - 1;
        let overlaps = pane_ranges_overlap(geometry.xoff, end, left, right);
        if candidate_pointer != pane_pointer && geometry.yoff == edge && overlaps {
            candidates.push(&*candidate_pointer);
        }
        candidate_pointer = window_pane_next(window_pointer, candidate_pointer);
    }
    window_pane_choose_best(&candidates)
}
pub unsafe fn window_pane_find_left(pane_pointer: *mut window_pane) -> *mut window_pane {
    if pane_pointer.is_null() {
        return ptr::null_mut();
    }

    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let pane_geometry = window_pane_full_size_geometry(pane_pointer);
    let mut edge = pane_geometry.xoff;
    if edge == 0 {
        edge = window.sx as i32 + 1;
    }
    let top = pane_geometry.yoff;
    let bottom = pane_geometry.yoff + pane_geometry.sy as i32;

    let mut candidates = Vec::new();
    let mut candidate_pointer = window_pane_first(window_pointer);
    while !candidate_pointer.is_null() {
        let geometry = window_pane_full_size_geometry(candidate_pointer);
        let end = geometry.yoff + geometry.sy as i32 - 1;
        let overlaps = pane_ranges_overlap(geometry.yoff, end, top, bottom);
        if candidate_pointer != pane_pointer && geometry.xoff + geometry.sx as i32 + 1 == edge && overlaps {
            candidates.push(&*candidate_pointer);
        }
        candidate_pointer = window_pane_next(window_pointer, candidate_pointer);
    }
    window_pane_choose_best(&candidates)
}
pub unsafe fn window_pane_find_right(pane_pointer: *mut window_pane) -> *mut window_pane {
    if pane_pointer.is_null() {
        return ptr::null_mut();
    }

    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let pane_geometry = window_pane_full_size_geometry(pane_pointer);
    let mut edge = pane_geometry.xoff + pane_geometry.sx as i32 + 1;
    if edge >= window.sx as i32 {
        edge = 0;
    }
    let top = pane.yoff;
    let bottom = pane.yoff + pane.sy as i32;

    let mut candidates = Vec::new();
    let mut candidate_pointer = window_pane_first(window_pointer);
    while !candidate_pointer.is_null() {
        let geometry = window_pane_full_size_geometry(candidate_pointer);
        let end = geometry.yoff + geometry.sy as i32 - 1;
        let overlaps = pane_ranges_overlap(geometry.yoff, end, top, bottom);
        if candidate_pointer != pane_pointer && geometry.xoff == edge && overlaps {
            candidates.push(&*candidate_pointer);
        }
        candidate_pointer = window_pane_next(window_pointer, candidate_pointer);
    }
    window_pane_choose_best(&candidates)
}
pub unsafe fn window_pane_stack_push(stack: *mut Vec<PaneKey>, pane_pointer: *mut window_pane) {
    if pane_pointer.is_null() {
        return;
    }
    window_pane_stack_remove(stack, pane_pointer);
    (*stack).insert(0, (*pane_pointer).model_key());
    (*pane_pointer)
        .flags
        .insert(PaneFlags::VISITED);
}
pub unsafe fn window_pane_stack_remove(stack: *mut Vec<PaneKey>, pane_pointer: *mut window_pane) {
    if pane_pointer.is_null()
        || !(*pane_pointer)
            .flags
            .contains(PaneFlags::VISITED)
    {
        return;
    }

    let pane_key = (*pane_pointer).model_key();
    if (*stack).contains(&pane_key) {
        (*stack).retain(|candidate| *candidate != pane_key);
    } else {
        // A cross-window swap can change the pane's parent before clearing its old history link.
        let mut owner = windows_first();
        while !owner.is_null() {
            if (*owner)
                .last_panes
                .contains(&pane_key)
            {
                (*owner)
                    .last_panes
                    .retain(|candidate| *candidate != pane_key);
                break;
            }
            owner = windows_next(owner);
        }
    }
    (*pane_pointer)
        .flags
        .remove(PaneFlags::VISITED);
}
pub unsafe fn winlink_clear_flags(winlink_pointer: *mut winlink) {
    let window_pointer = (*winlink_pointer).window();
    (*window_pointer).flags &= !WINDOW_ALERTFLAGS;

    let mut current_pointer = window_winlinks_first(window_pointer);
    while !current_pointer.is_null() {
        if (*current_pointer).flags & WINLINK_ALERTFLAGS != 0 {
            (*current_pointer).flags &= !WINLINK_ALERTFLAGS;
            let session_pointer = (*current_pointer).session();
            server_status_session(session_pointer);
        }
        current_pointer = window_winlinks_next(window_pointer, current_pointer);
    }
}
pub unsafe fn winlink_shuffle_up(session: *mut session, mut winlink: *mut winlink, before: i32) -> i32 {
    if winlink.is_null() {
        return -1;
    }
    let index = if before != 0 {
        (*winlink).idx
    } else {
        (*winlink).idx + 1
    };
    let mut last_index = index;
    while last_index < INT_MAX {
        if winlink_find_by_index(&raw mut (*session).windows, last_index).is_null() {
            break;
        }
        last_index += 1;
    }
    if last_index == INT_MAX {
        return -1;
    }
    while last_index > index {
        winlink = winlink_find_by_index(&raw mut (*session).windows, last_index - 1);
        winlinks_remove(&raw mut (*session).windows, winlink);
        (*winlink).idx += 1;
        winlinks_insert(&raw mut (*session).windows, winlink);
        last_index -= 1;
    }
    index
}
unsafe fn window_pane_input_callback(
    core_handle: crate::app::core::CoreHandle,
    client: *mut client,
    _path: *const c_char,
    error: i32,
    closed: i32,
    buffer: &[u8],
    input_data: *mut window_pane_input_data,
) -> usize {
    let input_length = buffer.len();
    let pane = window_pane_find_by_id(PaneId::new((*input_data).wp));
    let file_key = (*input_data).file;
    if file_key.is_some() && (pane.is_null() || (*client).flags & CLIENT_DEAD as u64 != 0) {
        if pane.is_null() {
            (*client).retval = 1;
            (*client).flags |= CLIENT_EXIT as u64;
        }
        file_cancel(core_handle, file_key.expect("pane input file key disappeared"));
    } else if file_key.is_none() || closed != 0 || error != 0 {
        cmdq_continue((*input_data).item);
        server_client_unref(client);
        drop(Box::from_raw(input_data));
    } else {
        input_parse_buffer(
            pane,
            buffer
                .as_ptr()
                .cast_mut(),
            input_length,
        );
    }
    input_length
}
pub unsafe fn window_pane_start_input(
    pane: *mut window_pane,
    queue_item: *mut cmdq_item,
    cause: *mut *mut c_char,
) -> i32 {
    let client = cmdq_get_client(queue_item);
    if !(*pane)
        .flags
        .contains(PaneFlags::EMPTY)
    {
        *cause = xstrdup(b"pane is not empty\0".as_ptr() as *const c_char);
        return -1;
    }
    if (*client).flags & (CLIENT_DEAD | CLIENT_EXITED) as u64 != 0 {
        return 1;
    }
    if !(*client)
        .session
        .is_null()
    {
        return 1;
    }
    let input_data = Box::into_raw(Box::new(window_pane_input_data {
        item: queue_item,
        wp: (*pane)
            .id
            .get(),
        file: None,
    }));
    let core_handle = (*client)
        .core_handle
        .expect("pane input client missing core handle");
    (*input_data).file = file_read(
        core_handle,
        client,
        b"-\0".as_ptr() as *const c_char,
        Some(Box::new(move |core, client, path, error, closed, buffer| {
            window_pane_input_callback(core, client, path, error, closed, buffer, input_data)
        })),
    );
    (*client).references += 1;
    0
}
pub unsafe fn window_pane_get_new_data(
    pane: *mut window_pane,
    offset: *mut window_pane_offset,
    size: *mut usize,
) -> *mut u8 {
    let Some(endpoint) = window_pane_endpoint(pane) else {
        *size = 0;
        return ptr::null_mut();
    };
    let input_length = endpoint
        .ingress
        .len();
    // A long-running pane can wrap its byte offsets; clamp a lagging cursor to retained input.
    let consumed = (*offset)
        .used
        .wrapping_sub((*pane).base_offset)
        .min(input_length);
    *size = input_length - consumed;
    endpoint
        .ingress
        .as_mut_ptr()
        .add(consumed)
}
pub unsafe fn window_pane_update_used_data(
    pane: *mut window_pane,
    offset: *mut window_pane_offset,
    mut size: usize,
) {
    // A long-running pane can wrap its byte offsets; retain the C counter arithmetic.
    let consumed = (*offset)
        .used
        .wrapping_sub((*pane).base_offset);
    let input_length = window_pane_input_len(pane);
    let available = input_length.wrapping_sub(consumed);
    if size > available {
        size = available;
    }
    (*offset).used = (*offset)
        .used
        .wrapping_add(size);
}
pub unsafe fn window_pane_default_cursor(pane: *mut window_pane) {
    screen_set_default_cursor((*pane).screen, (*pane).options);
}
pub unsafe fn window_pane_mode(pane: *mut window_pane) -> i32 {
    // SAFETY: The caller guarantees that the pane remains registered for this read.
    let pane = &*pane;
    let mode = pane.current_mode();
    if !mode.is_null() {
        if ptr::eq((*mode).mode, &window_copy_mode) {
            return WINDOW_PANE_COPY_MODE;
        }
        if ptr::eq((*mode).mode, &window_view_mode) {
            return WINDOW_PANE_VIEW_MODE;
        }
    }
    WINDOW_PANE_NO_MODE
}
pub unsafe fn window_pane_show_scrollbar(pane: *mut window_pane) -> i32 {
    // SAFETY: The caller guarantees that the pane remains registered for this read.
    let pane_ref = &*pane;
    let window = &*pane_ref.window();
    if pane_ref
        .base
        .saved_grid
        .is_some()
    {
        return 0;
    }
    let active_pointer = window.active();
    if window.flags & WINDOW_ZOOMED != 0 && !active_pointer.is_null() {
        let active_pane = &*active_pointer;
        let mode_entry = active_pane.current_mode();
        if !mode_entry.is_null()
            && (*mode_entry)
                .mode
                .flags
                & WINDOW_MODE_HIDE_SCROLLBARS
                != 0
        {
            return 0;
        }
    }
    if window.sb == PANE_SCROLLBARS_ALWAYS
        || window.sb == PANE_SCROLLBARS_AUTOHIDE
        || window.sb == PANE_SCROLLBARS_MODAL && window_pane_mode(pane) != WINDOW_PANE_NO_MODE
    {
        return 1;
    }
    0
}
pub unsafe fn window_pane_scrollbar_reserve(pane: *mut window_pane) -> i32 {
    if window_pane_show_scrollbar(pane) == 0 {
        return 0;
    }
    // SAFETY: The caller guarantees that the pane remains registered for this read.
    let pane = &*pane;
    let window = &*pane.window();
    (window.sb == PANE_SCROLLBARS_ALWAYS) as i32
}
pub unsafe fn window_pane_scrollbar_overlay(pane: *mut window_pane) -> i32 {
    if window_pane_show_scrollbar(pane) == 0 {
        return 0;
    }
    window_pane_scrollbar_auto_hide(pane)
}
pub unsafe fn window_pane_scrollbar_visible(pane: *mut window_pane) -> i32 {
    if window_pane_show_scrollbar(pane) == 0 {
        return 0;
    }
    if window_pane_scrollbar_auto_hide(pane) == 0 {
        return 1;
    }
    (*pane).sb_auto_visible
}
pub unsafe fn window_pane_scrollbar_start_timer(pane: *mut window_pane) {
    if window_pane_scrollbar_auto_hide(pane) == 0 || (*pane).sb_auto_visible == 0 {
        return;
    }
    // SAFETY: The caller guarantees that the pane remains registered while its deadline is armed.
    let pane_ref = &*pane;
    let window = &*pane_ref.window();
    let delay_milliseconds = (&mut *window.options).number(b"pane-scrollbars-timeout") as u32;
    let model = pane_ref
        .model
        .expect("registered pane has no model handle");
    let pane_key = pane_ref
        .key
        .expect("registered pane has no model key");
    let deadline_order = pane_ref
        .scrollbar_deadline_order
        .expect("registered pane has no scrollbar deadline order");
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(u64::from(delay_milliseconds));
    if model
        .try_arm(DeadlineOwner::Pane(pane_key), DeadlineKind::PaneScrollbar, deadline_order, deadline)
        .is_err()
    {
        crate::fatalx!("out of memory");
    }
}
pub unsafe fn window_pane_scrollbar_show(pane: *mut window_pane, start_timer: i32) {
    if window_pane_scrollbar_auto_hide(pane) == 0 {
        return;
    }
    if window_pane_show_scrollbar(pane) == 0 {
        return;
    }
    let changed = (*pane).sb_auto_visible == 0;
    if changed {
        (*pane).sb_auto_visible = 1;
    }
    let model = (*pane)
        .model
        .expect("registered pane has no model handle");
    let pane_key = (*pane)
        .key
        .expect("registered pane has no model key");
    model.disarm(DeadlineOwner::Pane(pane_key), DeadlineKind::PaneScrollbar);
    if start_timer != 0 {
        window_pane_scrollbar_start_timer(pane);
    }
    if changed {
        window_pane_scrollbar_redraw_visibility(pane);
    }
}
pub unsafe fn window_pane_scrollbar_hide(pane: *mut window_pane) {
    let model = (*pane)
        .model
        .expect("registered pane has no model handle");
    let pane_key = (*pane)
        .key
        .expect("registered pane has no model key");
    model.disarm(DeadlineOwner::Pane(pane_key), DeadlineKind::PaneScrollbar);
    (*pane).sb_auto_hover = 0;
    if (*pane).sb_auto_visible == 0 {
        return;
    }
    (*pane).sb_auto_visible = 0;
    window_pane_scrollbar_redraw_visibility(pane);
}
pub unsafe fn window_pane_get_bg(pane: *mut window_pane) -> i32 {
    let mut default_cell = Cell::default();
    let mut colour = window_pane_get_bg_control_client(pane);
    if colour == -1 {
        tty_default_colours(&raw mut default_cell, pane, ptr::null_mut());
        if default_cell
            .background
            .is_default_or_terminal()
        {
            colour = window_get_bg_client(pane);
        } else {
            colour = default_cell
                .background
                .into();
        }
    }
    colour
}
pub unsafe fn window_get_bg_client(pane: *mut window_pane) -> i32 {
    // SAFETY: The caller guarantees that the pane remains registered while its window is selected.
    let window = (&*pane).window();
    let mut client = server_clients.tqh_first;
    while !client.is_null() {
        if (*client).flags & CLIENT_UNATTACHEDFLAGS as u64 == 0 {
            if !((*client)
                .session
                .is_null()
                || session_has((*client).session, window) == 0)
            {
                if let Some(background) = (*client)
                    .tty
                    .bg
                {
                    return background.into();
                }
            }
        }
        client = (*client)
            .entry
            .tqe_next;
    }
    -1
}
pub unsafe fn window_pane_get_bg_control_client(pane: *mut window_pane) -> i32 {
    let Some(control_background) = (*pane).control_bg else {
        return -1;
    };
    let mut client = server_clients.tqh_first;
    while !client.is_null() {
        if (*client).flags & CLIENT_CONTROL as u64 != 0 {
            return control_background.into();
        }
        client = (*client)
            .entry
            .tqe_next;
    }
    -1
}
pub unsafe fn window_pane_get_fg(pane: *mut window_pane) -> i32 {
    // SAFETY: The caller guarantees that the pane remains registered while its window is selected.
    let window = (&*pane).window();
    let mut client = server_clients.tqh_first;
    while !client.is_null() {
        if (*client).flags & CLIENT_UNATTACHEDFLAGS as u64 == 0 {
            if !((*client)
                .session
                .is_null()
                || session_has((*client).session, window) == 0)
            {
                if let Some(foreground) = (*client)
                    .tty
                    .fg
                {
                    return foreground.into();
                }
            }
        }
        client = (*client)
            .entry
            .tqe_next;
    }
    -1
}
pub unsafe fn window_pane_get_fg_control_client(pane: *mut window_pane) -> i32 {
    let Some(control_foreground) = (*pane).control_fg else {
        return -1;
    };
    let mut client = server_clients.tqh_first;
    while !client.is_null() {
        if (*client).flags & CLIENT_CONTROL as u64 != 0 {
            return control_foreground.into();
        }
        client = (*client)
            .entry
            .tqe_next;
    }
    -1
}
pub unsafe fn window_pane_get_theme(pane: *mut window_pane) -> client_theme {
    if pane.is_null() {
        return client_theme::THEME_UNKNOWN;
    }
    // SAFETY: The caller guarantees that the non-null pane remains registered for this read.
    let window = (&*pane).window();
    let mut found_light = false;
    let mut found_dark = false;
    let mut client = server_clients.tqh_first;
    while !client.is_null() {
        if (*client).flags & CLIENT_UNATTACHEDFLAGS as u64 == 0 {
            if !((*client)
                .session
                .is_null()
                || session_has((*client).session, window) == 0)
            {
                match (*client).theme {
                    client_theme::THEME_LIGHT => {
                        found_light = true;
                    }
                    client_theme::THEME_DARK => {
                        found_dark = true;
                    }
                    client_theme::THEME_UNKNOWN | _ => {}
                }
            }
        }
        client = (*client)
            .entry
            .tqe_next;
    }
    if found_dark && !found_light {
        return client_theme::THEME_DARK;
    }
    if found_light && !found_dark {
        return client_theme::THEME_LIGHT;
    }
    match Colour::try_from(window_pane_get_bg(pane)) {
        Ok(background) => background.background_theme(),
        Err(_) => client_theme::THEME_UNKNOWN,
    }
}
pub unsafe fn window_pane_send_theme_update(pane: *mut window_pane) {
    if pane.is_null() || window_pane_exited(pane) != 0 {
        return;
    }
    if !(*pane)
        .flags
        .contains(PaneFlags::THEMECHANGED)
    {
        return;
    }
    // SAFETY: The caller guarantees that the pane and its selected screen remain valid for this check.
    let screen = &*(*pane).screen;
    if !screen
        .mode
        .contains(ScreenMode::THEME_UPDATES)
    {
        return;
    }
    let theme = window_pane_get_theme(pane);
    if theme == (*pane).last_theme {
        return;
    }
    (*pane).last_theme = theme;
    (*pane)
        .flags
        .remove(PaneFlags::THEMECHANGED);
    let pane_id = (*pane)
        .id
        .get();
    match theme {
        client_theme::THEME_LIGHT => {
            crate::log_debug!("window_pane_send_theme_update: %{pane_id} light theme");
            window_pane_write(pane, b"\x1B[?997;2n");
        }
        client_theme::THEME_DARK => {
            crate::log_debug!("window_pane_send_theme_update: %{pane_id} dark theme");
            window_pane_write(pane, b"\x1B[?997;1n");
        }
        client_theme::THEME_UNKNOWN => {
            crate::log_debug!("window_pane_send_theme_update: %{pane_id} unknown theme");
        }
        _ => {}
    };
}
pub unsafe fn window_pane_status_get_range(pane: *mut window_pane, column: u32, row: u32) -> *mut style_range {
    if pane.is_null() {
        return ptr::null_mut();
    }
    let ranges = &raw mut (*pane)
        .border_status_line
        .ranges;
    let pane_status = window_pane_get_pane_status(pane);
    let status_row = match pane_status {
        PANE_STATUS_TOP => ((*pane).yoff - 1) as u32,
        PANE_STATUS_BOTTOM => ((*pane).yoff + (*pane).sy as i32) as u32,
        _ => 0,
    };
    if pane_status == PANE_STATUS_OFF || status_row != row {
        return ptr::null_mut();
    }
    // Mouse positions in the first two border columns underflow the C u32 range coordinate.
    style_ranges_get_range(
        ranges,
        column
            .wrapping_sub((*pane).xoff as u32)
            .wrapping_sub(2),
    )
}
pub unsafe fn window_get_pane_lines(window: *mut window) -> pane_lines {
    pane_lines((&mut *(*window).options).number(b"pane-border-lines") as u32)
}
pub unsafe fn window_pane_get_pane_lines(pane: *mut window_pane) -> pane_lines {
    let options = if window_pane_is_floating(pane) == 0 {
        // SAFETY: The caller guarantees that the pane remains registered for this read.
        let pane = &*pane;
        let window = &*pane.window();
        window.options
    } else {
        (*pane).options
    };
    pane_lines((&mut *options).number(b"pane-border-lines") as u32)
}
pub unsafe fn window_get_pane_status(window: *mut window) -> i32 {
    let status = (&mut *(*window).options).number(b"pane-border-status") as i32;
    if status == PANE_STATUS_TOP_FLOATING || status == PANE_STATUS_BOTTOM_FLOATING {
        return PANE_STATUS_OFF;
    }
    status
}
pub unsafe fn window_pane_get_pane_status(pane: *mut window_pane) -> i32 {
    // SAFETY: The caller guarantees that the pane remains registered for this read.
    let pane_ref = &*pane;
    let mode_entry = pane_ref.current_mode();
    if !mode_entry.is_null()
        && (*mode_entry)
            .mode
            .flags
            & WINDOW_MODE_HIDE_PANE_STATUS
            != 0
        && pane_ref
            .flags
            .contains(PaneFlags::ZOOMED)
    {
        return PANE_STATUS_OFF;
    }
    if window_pane_is_floating(pane) == 0 {
        return window_get_pane_status(pane_ref.window());
    }
    if window_pane_get_pane_lines(pane).0 == pane_lines::PANE_LINES_NONE.0 {
        return PANE_STATUS_OFF;
    }
    let status = (&mut *pane_ref.options).number(b"pane-border-status") as i32;
    if status == PANE_STATUS_TOP_FLOATING {
        return PANE_STATUS_TOP;
    }
    if status == PANE_STATUS_BOTTOM_FLOATING {
        return PANE_STATUS_BOTTOM;
    }
    status
}
pub unsafe fn window_pane_is_floating(pane: *mut window_pane) -> i32 {
    // SAFETY: The caller guarantees that the pane remains registered for this read.
    let pane = &*pane;
    let Some(layout_cell) = pane.layout_cell() else {
        return 0;
    };
    let window = &*pane.window();
    window
        .layout
        .is_floating(layout_cell) as i32
}
