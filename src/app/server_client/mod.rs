use crate::app::core::{CoreHandle, CoreState, DeferredFree};
use crate::app::file::{
    file_fire_done, file_keys, file_pending_bytes, file_print_fmt, file_read_data, file_read_done,
    file_write_done, file_write_ready,
};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_from_client, cmd_find_from_mouse};
use crate::command::cmd_queue::QueueItemId;
use crate::command::cmd_queue::cmdq_get_callback;
use crate::command::cmd_queue::cmdq_get_command;
use crate::config::key_bindings::key_bindings_dispatch;
use crate::config::options::{
    OptionOwner, command as option_command, number as option_number, string as option_string,
};
use crate::environment::Environment;
use crate::format::{FormatTree, format_lost_client};
use crate::ipc::owned::PeerMessage;
use crate::mux::model::{ClientKey, FileScope, ModelRegistry, SessionKey, WindowKey};
pub use crate::mux::session::Session;
use crate::mux::session::{session_find_by_id, session_theme_changed, session_update_activity};
pub use crate::mux::window::{Pane, PaneBorderLines, VisibleRange, VisibleRanges, WinLink, Window};
use crate::mux::window::{
    PaneFlags, window_get_active_at, window_pane_contains, window_pane_drain_input, window_pane_find_by_id,
    window_pane_get_new_data, window_pane_get_pane_lines, window_pane_get_pane_status, window_pane_has_prompt,
    window_pane_input_len, window_pane_is_floating, window_pane_is_visible, window_pane_key, window_pane_paste,
    window_pane_scrollbar_overlay, window_pane_scrollbar_overlay_visible, window_pane_scrollbar_reserve,
    window_pane_scrollbar_show, window_pane_scrollbar_start_timer, window_pane_scrollbar_visible,
    window_pane_send_resize, window_pane_send_theme_update, window_pane_set_mode, window_pane_set_read_enabled,
    window_pane_status_get_range, window_pane_tree_first, window_pane_tree_next, window_redraw_active_switch,
    window_set_active_pane, window_update_focus, window_winlinks_first, window_winlinks_next, windows_first,
    windows_next, winlink_find_by_index,
};
use crate::mux::{PaneId, SessionId};
pub use crate::process::proc::MessageType;
use crate::process::proc::{
    PeerDispatch, PeerId, Process, proc_add_peer, proc_add_peer_connection, proc_kill_peer, proc_remove_peer,
};
use crate::runtime::buffer::Buffer;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::io::{ModelLink, UnregisteredResource};
use crate::runtime::witness::Descriptor;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen::{ProgressBar, Screen};
use crate::terminal::style::RangeType;
pub use crate::terminal::tty::Tty;
use crate::terminal::tty::{
    TtyFlags, tty_block_maybe, tty_close, tty_cursor, tty_drive, tty_free, tty_handle_deadline, tty_invalidate,
    tty_margin_off, tty_open, tty_output_len, tty_region_off, tty_repeat_requests, tty_reset, tty_resize,
    tty_send_requests, tty_set_path, tty_set_progress_bar, tty_set_title, tty_start_tty, tty_stop_tty,
    tty_submit_output, tty_sync_end, tty_update_client_offset, tty_update_mode, tty_window_offset,
};
use crate::terminal::tty_driver::{TtyDriverEvent, TtyTerminalCause};
use crate::terminal::tty_keys::MouseEvent;
pub use crate::ui::prompt::PromptKeyResult;
pub use crate::ui::status::StatusLine;
use crate::ui::status::{
    status_at_line, status_free, status_get_range, status_handle_deadline, status_init, status_line_size,
    status_message_clear, status_prompt_cursor, status_timer_start,
};
use bstr::BString;
use nix::unistd::Pid;
use std::collections::VecDeque;
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd};
use std::ptr;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

use crate::command::arguments::args_from_vector;
use crate::command::cmd::{CmdEntryFlags, CmdError, CmdFlow, CmdResult};
use crate::command::cmd_parse::cmd_parse_from_arguments;
pub use crate::config::key_bindings::{KeyBinding, KeyTable, KeyTableRef};
pub use crate::control::ControlState;
use crate::terminal::input::{InputRequestId, input_cancel_requests, input_handle_deadline};
pub use crate::terminal::tty::TtyCode;
pub use crate::ui::prompt::Prompt;
pub use crate::ui::screen_redraw::RedrawScene;

use crate::app::server::server_clients;
use crate::app::server_fn::{
    server_destroy_pane, server_kill_pane, server_redraw_client, server_redraw_window_borders,
    server_status_client, server_status_window,
};
use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::alerts::alerts_check_session;
use crate::mux::names::check_window_name;
use crate::mux::resize::{recalculate_size, resize_window};

use crate::mux::window::window_pane_prompt_key;
use crate::mux::window_visible::window_visible_ranges;
use crate::ui::menu::{menu_close, menu_get_cursor, menu_key, menu_screen};
use crate::ui::popup::PopupState;
use crate::ui::screen_redraw::{redraw_pane, redraw_pane_scrollbar, redraw_screen};
use crate::ui::window_copy::window_copy_add;

use crate::app::log::{LogBytes, log_get_level};
use crate::app::server::{current_time, server_proc, server_update_socket};
use crate::app::server_fn::server_check_unattached;
use crate::app::tmux::{c_bytes, checkshell, find_home, setblocking};
use crate::command::cmd::{cmd_free_argv, cmd_unpack_argv};
use crate::command::cmd_queue::cmdq_get_error;
use crate::config::cfg::{ConfigState, start_cfg};
use crate::mux::resize::recalculate_sizes;
use crate::mux::window_visible::window_position_is_visible;
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
pub use crate::platform::libc_bindings::timeval;
use crate::platform::libc_bindings::{access, free, gettimeofday, isatty, sscanf, ttyname};
use crate::platform::xmalloc::xstrdup;
use crate::terminal::colour::{Colour, ThemeColour};
use crate::terminal::tty_features::{TerminalFeatures, tty_get_features};
use crate::terminal::utf8::{strvis_bytes, utf8_sanitize};
use crate::ui::window_copy::window_view_mode;

pub struct Client {
    pub name: Option<BString>,
    pub peer: Option<PeerId>,
    pub user: Option<BString>,
    pub control_state: Option<Box<ControlState>>,
    pub pause_age: u32,
    pub pid: Pid,
    /// The TTY root's descriptor, aliased for the terminal code that still
    /// asks the client for it. This is a borrow and never an owner: it is set
    /// once the resource table has taken stdin, and cleared when that resource
    /// closes.
    pub fd: i32,
    pub(crate) identified: IdentifiedDescriptors,
    pub retval: i32,
    pub creation_time: timeval,
    pub activity_time: timeval,
    pub last_activity_time: timeval,
    pub environ: Environment,
    pub title: Option<BString>,
    pub path: Option<BString>,
    pub cwd: Option<BString>,
    pub progress_bar: ProgressBar,
    pub term_name: Option<BString>,
    pub term_features: TerminalFeatures,
    pub term_nofeatures: TerminalFeatures,
    pub term_type: Option<BString>,
    pub term_caps: Vec<BString>,
    pub ttyname: Option<BString>,
    pub tty: Tty,
    pub written: usize,
    pub discarded: usize,
    pub redraw: usize,
    pub redraw_scene: Option<Box<RedrawScene>>,
    pub(crate) repeat_deadline_order: Option<DeadlineDispatchOrder>,
    pub(crate) click_deadline_order: Option<DeadlineDispatchOrder>,
    pub click_location: Option<MouseLocation>,
    pub click_pane: Option<PaneId>,
    pub(crate) exit_deadline_order: Option<DeadlineDispatchOrder>,
    pub click_button: u32,
    pub click_event: MouseEvent,
    pub status: StatusLine,
    pub(crate) status_deadline_order: Option<DeadlineDispatchOrder>,
    pub(crate) format_cycle_deadline_order: Option<DeadlineDispatchOrder>,
    pub theme: ClientTheme,
    /// Parser-owned requests awaiting replies from this client's terminal.
    pub(crate) input_requests: VecDeque<InputRequestId>,
    pub flags: ClientFlags,
    pub exit_type: ClientExitType,
    pub exit_msgtype: MessageType,
    pub exit_session: BString,
    pub exit_message: Option<BString>,
    key_table: Option<KeyTableRef>,
    pub last_key: Key,
    pub paste_time: i64,
    pub message_ignore_keys: bool,
    pub message_ignore_styles: bool,
    /// The status-line message this client is showing, owned here for as long
    /// as it is shown. `None` is "no message", which is what the status line
    /// tests before drawing; a message that happens to be empty is still a
    /// message, so it is `Some` with empty contents.
    pub(crate) message_string: Option<BString>,
    pub(crate) message_deadline_order: Option<DeadlineDispatchOrder>,
    pub prompt: Option<Box<Prompt>>,
    session: Option<SessionKey>,
    last_session: Option<SessionKey>,
    /// Resolved value of each `ThemeColour`; never itself a theme colour.
    pub theme_colours: [Colour; ThemeColour::COUNT],
    pan_window: Option<WindowKey>,
    pub pan_ox: u32,
    pub pan_oy: u32,
    pub(crate) overlay: Option<Box<PopupState>>,
    pub(crate) overlay_deadline_order: Option<DeadlineDispatchOrder>,
    pub source_file_depth: usize,
    clipboard_panes: Vec<u32>,
    pub(crate) core_handle: Option<CoreHandle>,
    pub(crate) model_key: Option<ClientKey>,
    pub(crate) teardown_started: bool,
}

impl Client {
    /// A client with no peer, session, terminal resource, or pending work.
    pub(crate) fn empty() -> Client {
        Client {
            name: None,
            peer: None,
            user: None,
            control_state: None,
            pause_age: 0,
            pid: Pid::from_raw(0),
            fd: 0,
            identified: IdentifiedDescriptors::default(),
            retval: 0,
            creation_time: timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            activity_time: timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            last_activity_time: timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            environ: Environment::default(),
            title: None,
            path: None,
            cwd: None,
            progress_bar: ProgressBar {
                state: crate::terminal::screen::ProgressBarState::PROGRESS_BAR_HIDDEN,
                progress: 0,
            },
            term_name: None,
            term_features: TerminalFeatures::empty(),
            term_nofeatures: TerminalFeatures::empty(),
            term_type: None,
            term_caps: Vec::new(),
            ttyname: None,
            tty: Tty::new(),
            written: 0,
            discarded: 0,
            redraw: 0,
            redraw_scene: None,
            repeat_deadline_order: None,
            click_deadline_order: None,
            click_location: None,
            click_pane: None,
            exit_deadline_order: None,
            click_button: 0,
            click_event: MouseEvent::default(),
            status: StatusLine {
                screen: Screen::default(),
                active: ptr::null_mut(),
                references: 0,
                prompt_cx: 0,
                style: Default::default(),
                entries: std::array::from_fn(|_| Default::default()),
            },
            status_deadline_order: None,
            format_cycle_deadline_order: None,
            theme: ClientTheme::THEME_UNKNOWN,
            input_requests: VecDeque::new(),
            flags: ClientFlags::empty(),
            exit_type: ClientExitType::default(),
            exit_msgtype: MessageType(0),
            exit_session: BString::default(),
            exit_message: None,
            key_table: None,
            last_key: Key::NONE,
            paste_time: 0,
            message_ignore_keys: false,
            message_ignore_styles: false,
            message_string: None,
            message_deadline_order: None,
            prompt: None,
            session: None,
            last_session: None,
            theme_colours: [Colour::Default; ThemeColour::COUNT],
            pan_window: None,
            pan_ox: 0,
            pan_oy: 0,
            overlay: None,
            overlay_deadline_order: None,
            source_file_depth: 0,
            clipboard_panes: Vec::new(),
            core_handle: None,
            model_key: None,
            teardown_started: false,
        }
    }

    pub(crate) fn registry_identity(&self) -> (CoreHandle, ClientKey) {
        (
            self.core_handle
                .expect("client missing core handle"),
            self.model_key
                .expect("client missing model key"),
        )
    }

    fn set_registry_identity(&mut self, core: CoreHandle, key: ClientKey) {
        self.core_handle = Some(core);
        self.model_key = Some(key);
        self.tty
            .set_client_identity(core, key);
    }

    pub(crate) fn name(&self) -> &[u8] {
        self.name
            .as_ref()
            .map_or(b"", |name| name.as_slice())
    }

    pub(crate) fn tty_name(&self) -> &[u8] {
        self.ttyname
            .as_ref()
            .map_or(b"", |name| name.as_slice())
    }

    pub(crate) fn peer_id(&self) -> Option<PeerId> {
        self.peer
    }

    pub(crate) fn send(
        &self,
        process: &mut Process,
        message_type: MessageType,
        payload: &[u8],
    ) -> Result<(), ()> {
        let Some(peer_id) = self.peer else {
            return Err(());
        };
        let Some(peer) = process.peer_mut(peer_id) else {
            return Err(());
        };
        peer.send(message_type, payload, None)
            .map_err(|_| ())
    }

    /// Borrows the control-mode state for one non-reentrant operation.
    pub(crate) fn control_state(&self) -> Option<&ControlState> {
        self.control_state
            .as_deref()
    }

    /// Mutably borrows the control-mode state for one non-reentrant operation.
    pub(crate) fn control_state_mut(&mut self) -> Option<&mut ControlState> {
        self.control_state
            .as_deref_mut()
    }

    /// Borrows the active status prompt without exposing its owned allocation.
    pub(crate) fn prompt(&self) -> Option<&Prompt> {
        self.prompt
            .as_deref()
    }

    /// Mutably borrows the active status prompt for one non-reentrant operation.
    pub(crate) fn prompt_mut(&mut self) -> Option<&mut Prompt> {
        self.prompt
            .as_deref_mut()
    }

    /// Borrows the cached redraw scene without exposing its owned allocation.
    pub(crate) fn redraw_scene(&self) -> Option<&RedrawScene> {
        self.redraw_scene
            .as_deref()
    }

    /// Mutably borrows the cached redraw scene for one non-reentrant operation.
    pub(crate) fn redraw_scene_mut(&mut self) -> Option<&mut RedrawScene> {
        self.redraw_scene
            .as_deref_mut()
    }

    pub(crate) fn identified(&mut self) -> &mut IdentifiedDescriptors {
        &mut self.identified
    }

    /// Clones the client's counted key-table reference for use across callbacks.
    pub fn key_table_ref(&self) -> Option<KeyTableRef> {
        self.key_table
            .clone()
    }

    /// Replaces the client's counted key-table reference.
    pub fn set_key_table(&mut self, key_table: KeyTableRef) {
        self.key_table = Some(key_table);
    }

    /// Releases the client's counted key-table reference at client teardown.
    pub fn clear_key_table(&mut self) {
        self.key_table = None;
    }

    fn resolve_model<T>(&self, resolve: impl FnOnce(&mut ModelRegistry) -> *mut T) -> *mut T {
        let core = self
            .core_handle
            .expect("client with a model key must have a core handle");
        // SAFETY: a registered client's handle names the live role core; the lookup does not re-enter
        // the registry or retain a reference past the closure.
        unsafe { core.with_registry(resolve) }
    }

    fn resolve_session(&self, key: Option<SessionKey>) -> *mut Session {
        let Some(key) = key else {
            return ptr::null_mut();
        };
        self.resolve_model(|registry| match registry.session(key) {
            Some(session) => ptr::from_ref(session).cast_mut(),
            None => ptr::null_mut(),
        })
    }

    /// Returns the attached session, or null when it has gone stale.
    pub fn session(&self) -> *mut Session {
        self.resolve_session(self.session_key())
    }

    /// Returns the stored attached-session key without checking whether it still resolves.
    pub(crate) fn session_key(&self) -> Option<SessionKey> {
        self.session
    }

    /// Assigns the attached session without running attach or focus side effects.
    pub fn set_session(&mut self, session: Option<&Session>) {
        self.session = session.map(|session| {
            session
                .key
                .expect("client session must be registered")
        });
    }

    /// Returns the previous session, or null when it has gone stale.
    pub fn last_session(&self) -> *mut Session {
        self.resolve_session(self.last_session_key())
    }

    /// Returns the stored previous-session key without checking whether it still resolves.
    pub(crate) fn last_session_key(&self) -> Option<SessionKey> {
        self.last_session
    }

    /// Records the previous session without changing the current attachment.
    pub fn set_last_session(&mut self, session: Option<&Session>) {
        self.last_session = session.map(|session| {
            session
                .key
                .expect("client last session must be registered")
        });
    }

    /// Returns the window whose pan offset is retained, or null when it has gone stale.
    pub fn pan_window(&self) -> *mut Window {
        let Some(key) = self.pan_window_key() else {
            return ptr::null_mut();
        };
        self.resolve_model(|registry| match registry.window(key) {
            Some(window) => ptr::from_ref(window).cast_mut(),
            None => ptr::null_mut(),
        })
    }

    /// Returns the stored pan-window key without checking whether it still resolves.
    pub(crate) fn pan_window_key(&self) -> Option<WindowKey> {
        self.pan_window
    }

    /// Records the window whose pan offset should remain fixed.
    pub fn set_pan_window(&mut self, window: Option<&Window>) {
        self.pan_window = window.map(|window| {
            window
                .key
                .expect("client pan window must be registered")
        });
    }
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
/// # Safety
///
/// `client` must point at a live client, and the returned borrow must not
/// outlive it.
pub(crate) unsafe fn client_identified<'a>(client: *mut Client) -> &'a mut IdentifiedDescriptors {
    (&mut *client).identified()
}

pub use crate::config::key_string::Key;
use crate::config::key_string::KeyModifiers;
use crate::config::key_string::{KeyType, MouseLocation};
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{_PATH_BSHELL, _PATH_TTY, X_OK};
pub use crate::platform::libc_bindings::{STDERR_FILENO, STDIN_FILENO, STDOUT_FILENO};
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NOSLASH, VIS_OCTAL};

fn server_client_core(client: &Client) -> (CoreHandle, ClientKey) {
    client.registry_identity()
}

macro_rules! with_client_registry {
    ($client:expr, $use_registry:expr) => {{
        let (core, key) = server_client_core($client);
        // SAFETY: a registered client is used only while its role owns this core.
        unsafe { core.with_registry(|registry| ($use_registry)(registry, key)) }
    }};
}

mod appearance;
mod attachment;
mod clipping;
mod flags;
mod key_table;
mod lifecycle;
mod notifications;
mod output;
mod overlay;
mod paste;
mod protocol;
mod types;

pub use appearance::*;
pub use attachment::*;
pub use clipping::*;
pub use flags::*;
pub use key_table::*;
pub use lifecycle::*;
use notifications::*;
pub(crate) use output::*;
pub use overlay::*;
use paste::*;
pub use protocol::*;
pub use types::*;







unsafe fn server_client_in_scrollbar_area(pane_pointer: *mut Pane, mouse_x: i32, mouse_y: i32) -> bool {
    let pane = &*pane_pointer;
    let window = &*pane.window();
    if window_pane_scrollbar_overlay(pane_pointer) == 0 {
        return false;
    }
    if mouse_y < pane.yoff || mouse_y >= pane.yoff + pane.sy as i32 {
        return false;
    }
    let width = pane
        .scrollbar_style
        .scrollbar_width() as u32;
    let pad = pane
        .scrollbar_style
        .scrollbar_pad() as u32;
    let mut total = width + pad;
    if total == 0 || total > pane.sx {
        total = pane.sx;
    }
    let (start, end) = if window.sb_pos == PANE_SCROLLBARS_LEFT {
        (pane.xoff, pane.xoff + total as i32 - 1)
    } else {
        let end = pane.xoff + pane.sx as i32 - 1;
        (end - total as i32 + 1, end)
    };
    mouse_x >= start && mouse_x <= end
}
unsafe fn server_client_update_scrollbar_hover(
    client: &Client,
    event_type: KeyType,
    mouse_x: i32,
    mouse_y: i32,
) {
    let session = &*client.session();
    let current_winlink = &*session.current();
    let window = current_winlink.window();
    if event_type != KeyType::MouseMove {
        return;
    }
    let mut pane = crate::mux::window::window_pane_first(window);
    while !pane.is_null() {
        if window_pane_is_visible(pane) != 0 {
            if server_client_in_scrollbar_area(pane, mouse_x, mouse_y) {
                (*pane).sb_auto_hover = 1;
                window_pane_scrollbar_show(pane, 1);
            } else {
                (*pane).sb_auto_hover = 0;
                window_pane_scrollbar_start_timer(pane);
            }
        }
        pane = crate::mux::window::window_pane_next(window, pane);
    }
}
unsafe fn server_client_check_mouse_in_pane(
    pane_pointer: *mut Pane,
    mouse_x: i32,
    mouse_y: i32,
) -> (MouseLocation, u32) {
    let pane = &*pane_pointer;
    let window_pointer = pane.window();
    let window = &*window_pointer;
    let pane_status = window_pane_get_pane_status(pane_pointer);
    let scrollbar_overlay = window_pane_scrollbar_overlay(pane_pointer);
    let (mut scrollbar_width, mut scrollbar_pad) = if window_pane_scrollbar_visible(pane_pointer) != 0 {
        let mut width = pane
            .scrollbar_style
            .scrollbar_width();
        let pad = pane
            .scrollbar_style
            .scrollbar_pad();
        if scrollbar_overlay != 0 && width > pane.sx as i32 {
            width = pane.sx as i32;
        }
        (width, pad)
    } else {
        (0, 0)
    };
    let pane_status_line = if pane_status == PANE_STATUS_TOP {
        pane.yoff - 1
    } else if pane_status == PANE_STATUS_BOTTOM {
        pane.yoff + pane.sy as i32
    } else {
        -1
    };
    let mut border_left = pane.xoff - 1;
    if scrollbar_overlay == 0 && window.sb_pos == PANE_SCROLLBARS_LEFT {
        border_left -= scrollbar_pad + scrollbar_width;
    }
    if scrollbar_overlay != 0
        && scrollbar_width != 0
        && mouse_y >= pane.yoff
        && mouse_y < pane.yoff + pane.sy as i32
        && mouse_x >= pane.xoff
        && mouse_x < pane.xoff + pane.sx as i32
    {
        let (scrollbar_start, scrollbar_end) = if window.sb_pos == PANE_SCROLLBARS_LEFT {
            let start = pane.xoff;
            (start, start + scrollbar_width - 1)
        } else {
            let end = pane.xoff + pane.sx as i32 - 1;
            (end - scrollbar_width + 1, end)
        };
        if mouse_x >= scrollbar_start && mouse_x <= scrollbar_end {
            let slider_top = pane.yoff + pane.sb_slider_y as i32;
            let slider_bottom = slider_top + pane.sb_slider_h as i32 - 1;
            if mouse_y < slider_top {
                return (MouseLocation::ScrollbarUp, 0);
            } else if mouse_y <= slider_bottom {
                return (MouseLocation::ScrollbarSlider, (mouse_y - slider_top) as u32);
            } else {
                return (MouseLocation::ScrollbarDown, 0);
            }
        }
        return (MouseLocation::Pane, 0);
    }
    if (pane_status != PANE_STATUS_OFF && mouse_y != pane_status_line && mouse_y != pane.yoff + pane.sy as i32
        || pane.yoff == 0 && mouse_y < pane.sy as i32
        || mouse_y >= pane.yoff && mouse_y < pane.yoff + pane.sy as i32)
        && (window.sb_pos == PANE_SCROLLBARS_RIGHT
            && mouse_x < pane.xoff + pane.sx as i32 + scrollbar_pad + scrollbar_width
            || window.sb_pos == PANE_SCROLLBARS_LEFT
                && mouse_x < pane.xoff + pane.sx as i32 - scrollbar_pad - scrollbar_width)
    {
        if window.sb_pos == PANE_SCROLLBARS_RIGHT
            && (mouse_x >= pane.xoff + pane.sx as i32 + scrollbar_pad
                && mouse_x < pane.xoff + pane.sx as i32 + scrollbar_pad + scrollbar_width)
            || window.sb_pos == PANE_SCROLLBARS_LEFT
                && (mouse_x >= pane.xoff - scrollbar_pad - scrollbar_width
                    && mouse_x < pane.xoff - scrollbar_pad)
        {
            let slider_top = pane.yoff + pane.sb_slider_y as i32;
            let slider_bottom = slider_top + pane.sb_slider_h as i32 - 1;
            if mouse_y < slider_top {
                return (MouseLocation::ScrollbarUp, 0);
            } else if mouse_y <= slider_bottom {
                return (MouseLocation::ScrollbarSlider, (mouse_y - slider_top) as u32);
            } else {
                return (MouseLocation::ScrollbarDown, 0);
            }
        } else if window_pane_is_floating(pane_pointer) != 0
            && window_pane_get_pane_lines(pane_pointer).0 != PaneBorderLines::PANE_LINES_NONE.0
            && (mouse_x == border_left || mouse_y == pane.yoff - 1 || mouse_y == pane.yoff + pane.sy as i32)
        {
            return (MouseLocation::Border, 0);
        } else {
            return (MouseLocation::Pane, 0);
        }
    }
    let mut border_pane_pointer = crate::mux::window::window_pane_first(window_pointer);
    while !border_pane_pointer.is_null() {
        let border_pane = &*border_pane_pointer;
        if window_pane_is_visible(border_pane_pointer) != 0
            && !(window_pane_is_floating(border_pane_pointer) != 0
                && window_pane_get_pane_lines(border_pane_pointer).0 == PaneBorderLines::PANE_LINES_NONE.0)
        {
            if window_pane_scrollbar_reserve(border_pane_pointer) != 0 {
                scrollbar_width = border_pane
                    .scrollbar_style
                    .scrollbar_width();
                scrollbar_pad = border_pane
                    .scrollbar_style
                    .scrollbar_pad();
            } else {
                scrollbar_width = 0;
                scrollbar_pad = 0;
            }
            let border_top = border_pane.yoff - 1;
            let border_bottom = border_pane.yoff + border_pane.sy as i32;
            border_left = border_pane.xoff - 1;
            let border_right = if window.sb_pos == PANE_SCROLLBARS_LEFT {
                border_left -= scrollbar_pad + scrollbar_width;
                border_pane.xoff + border_pane.sx as i32
            } else {
                border_pane.xoff + border_pane.sx as i32 + scrollbar_pad + scrollbar_width
            };
            if mouse_y >= border_pane.yoff - 1 && mouse_y <= border_bottom {
                if mouse_x == border_right {
                    break;
                }
                if window_pane_is_floating(pane_pointer) != 0 && mouse_x == border_left {
                    break;
                }
            }
            if mouse_x >= border_left && mouse_x <= border_pane.xoff + border_pane.sx as i32 {
                if mouse_y == border_bottom || mouse_y == border_top {
                    break;
                }
            }
        }
        border_pane_pointer = crate::mux::window::window_pane_next(window_pointer, border_pane_pointer);
    }
    if border_pane_pointer.is_null() {
        (MouseLocation::Nowhere, 0)
    } else {
        (MouseLocation::Border, 0)
    }
}
unsafe fn server_client_check_mouse(mut c: *mut Client, event: &mut KeyEvent) -> Key {
    let mut m: *mut MouseEvent = &raw mut event.m;
    let client = &*c;
    let mut s: *mut Session = client.session();
    let mut fs: *mut Session = ptr::null_mut();
    let session = &*s;
    let current_winlink = &*session.current();
    let mut w: *mut Window = current_winlink.window();
    let mut fwl: *mut WinLink = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut fwp: *mut Pane = ptr::null_mut();
    let mut lwp: *mut Pane = ptr::null_mut();
    let mut x: u32 = 0;
    let mut y: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut px: u32 = 0;
    let mut py: u32 = 0;
    let mut n: u32 = 0;
    let mut sl_mpos = 0;
    let mut b: u32 = 0;
    let mut bn: u32 = 0;
    let mut ignore = false;
    let mut modal_drag = false;
    let mut key = Key::default();
    let (core, client_key) = server_client_core(&*c);
    let deadline_owner = DeadlineOwner::Client(client_key);
    let mut event_type = KeyType::NoType;
    let mut loc: MouseLocation = MouseLocation::Nowhere;
    crate::log_debug!(
        "{} mouse {:02x} at {},{} (last {},{}) ({})",
        LogBytes((*c).name()),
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
        != -1
    {
        lwp = window_pane_find_by_id(
            core.state(),
            PaneId::new(
                (*c).tty
                    .mouse_last_pane as u32,
            ),
        );
        if !lwp.is_null() {
            crate::log_debug!(
                "{} mouse last pane %{}",
                LogBytes((*c).name()),
                (*lwp)
                    .id
                    .get()
            );
        }
    }
    '_have_event: {
        if event.key == Key::DOUBLECLICK {
            event_type = KeyType::DoubleClick;
            x = (*m).x;
            y = (*m).y;
            b = (*m).button;
            ignore = true;
            crate::log_debug!("double-click at {x},{y}");
        } else if (*m).sgr_type != ' ' as u32
            && (*m).sgr_button & MOUSE_MASK_DRAG != 0
            && (*m).sgr_button & MOUSE_MASK_BUTTONS == 3
            || (*m).sgr_type == ' ' as u32
                && (*m).button & MOUSE_MASK_DRAG != 0
                && (*m).button & MOUSE_MASK_BUTTONS == 3
                && (*m).last_button & MOUSE_MASK_BUTTONS == 3
        {
            event_type = KeyType::MouseMove;
            x = (*m).x;
            y = (*m).y;
            b = 0;
            crate::log_debug!("move at {x},{y}");
        } else if (*m).button & MOUSE_MASK_DRAG != 0 {
            event_type = KeyType::MouseDrag;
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
                crate::log_debug!("drag update at {x},{y}");
            } else {
                x = (*m).last_x;
                y = (*m).last_y;
                b = (*m).last_button;
                crate::log_debug!("drag start at {x},{y}");
            }
        } else if (*m).button & MOUSE_MASK_BUTTONS == MOUSE_WHEEL_UP
            || (*m).button & MOUSE_MASK_BUTTONS == MOUSE_WHEEL_DOWN
        {
            if (*m).button & MOUSE_MASK_BUTTONS == MOUSE_WHEEL_UP {
                event_type = KeyType::WheelUp;
            } else {
                event_type = KeyType::WheelDown;
            }
            x = (*m).x;
            y = (*m).y;
            b = (*m).button;
            crate::log_debug!("wheel at {x},{y}");
        } else if (*m).button & MOUSE_MASK_BUTTONS == 3 {
            event_type = KeyType::MouseUp;
            x = (*m).x;
            y = (*m).y;
            b = (*m).last_button;
            if (*m).sgr_type == 'm' as u32 {
                b = (*m).sgr_button;
            }
            crate::log_debug!("up at {x},{y}");
        } else {
            if (*c)
                .flags
                .intersects(ClientFlags::DOUBLE_CLICK)
            {
                core.disarm(deadline_owner, DeadlineKind::ClientClick);
                (*c).flags
                    .remove(ClientFlags::DOUBLE_CLICK);
                event_type = KeyType::SecondClick;
                x = (*m).x;
                y = (*m).y;
                b = (*m).button;
                crate::log_debug!("second-click at {x},{y}");
                (*c).flags
                    .insert(ClientFlags::TRIPLE_CLICK);
            } else if (*c)
                .flags
                .intersects(ClientFlags::TRIPLE_CLICK)
            {
                core.disarm(deadline_owner, DeadlineKind::ClientClick);
                (*c).flags
                    .remove(ClientFlags::TRIPLE_CLICK);
                event_type = KeyType::TripleClick;
                x = (*m).x;
                y = (*m).y;
                b = (*m).button;
                crate::log_debug!("triple-click at {x},{y}");
                break '_have_event;
            }
            if event_type == KeyType::NoType {
                event_type = KeyType::MouseDown;
                x = (*m).x;
                y = (*m).y;
                b = (*m).button;
                crate::log_debug!("down at {x},{y}");
                (*c).flags
                    .insert(ClientFlags::DOUBLE_CLICK);
            }
        }
    }
    if event_type == KeyType::NoType {
        return Key::UNKNOWN;
    }
    (*m).session_id = (*s)
        .id
        .get() as i32;
    (*m).window_id = -1;
    (*m).pane_id = -1;
    (*m).ignore = ignore;
    (*m).status_at = status_at_line(c);
    (*m).status_lines = status_line_size(c);
    if (*m).status_at != -1
        && y >= (*m).status_at as u32
        // A terminal reply can make the status start wrap past the tty height.
        && y < ((*m).status_at as u32).wrapping_add((*m).status_lines)
    {
        match status_get_range(c, x, y - (*m).status_at as u32) {
            None => loc = MouseLocation::StatusDefault,
            Some(range) => match range.range_type {
                RangeType::None => {
                    return Key::UNKNOWN;
                }
                RangeType::Left => {
                    crate::log_debug!("mouse range: left");
                    loc = MouseLocation::StatusLeft;
                }
                RangeType::Right => {
                    crate::log_debug!("mouse range: right");
                    loc = MouseLocation::StatusRight;
                }
                RangeType::Pane => {
                    fwp = window_pane_find_by_id(core.state(), PaneId::new(range.range_argument));
                    if fwp.is_null() {
                        return Key::UNKNOWN;
                    }
                    (*m).pane_id = range.range_argument as i32;
                    crate::log_debug!("mouse range: pane %{}", (*m).pane_id);
                    loc = MouseLocation::Status;
                }
                RangeType::Window => {
                    fwl = winlink_find_by_index(&raw mut (*s).windows, range.range_argument as i32);
                    if fwl.is_null() {
                        return Key::UNKNOWN;
                    }
                    let winlink = &*fwl;
                    let window = &*winlink.window();
                    (*m).window_id = window
                        .id
                        .get() as i32;
                    crate::log_debug!("mouse range: window @{}", (*m).window_id);
                    loc = MouseLocation::Status;
                }
                RangeType::Session => {
                    fs = session_find_by_id(core.state(), SessionId::new(range.range_argument));
                    if fs.is_null() {
                        return Key::UNKNOWN;
                    }
                    (*m).session_id = range.range_argument as i32;
                    crate::log_debug!("mouse range: session ${}", (*m).session_id);
                    loc = MouseLocation::Status;
                }
                RangeType::User => {
                    crate::log_debug!("mouse range: user");
                    loc = MouseLocation::Status;
                }
                RangeType::Control => {
                    n = range.range_argument;
                    crate::log_debug!("mouse range: control {n}");
                    loc = MouseLocation::try_from((MouseLocation::Control0 as u32) + n)
                        .expect("control ranges are 0-9");
                }
            },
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
        if (*m).status_at == 0 && y >= (*m).status_lines {
            py = y - (*m).status_lines;
        } else if (*m).status_at > 0 && y >= (*m).status_at as u32 {
            py = ((*m).status_at - 1) as u32;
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
        crate::log_debug!(
            "mouse window @{} at {},{} ({}x{})",
            (*w).id
                .get(),
            (*m).offset_x,
            (*m).offset_y,
            sx,
            sy,
        );
        if px > sx || py > sy {
            server_client_update_scrollbar_hover(&*c, event_type, -1, -1);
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
                    != 0
                && (event_type == KeyType::MouseDrag || event_type == KeyType::MouseUp)
            {
                modal_drag = true;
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
                server_client_update_scrollbar_hover(&*c, event_type, -1, -1);
                (*c).tty
                    .mouse_drag_update = None;
                (*c).tty
                    .mouse_drag_release = None;
                (*c).tty
                    .mouse_drag_flag = 0;
                (*c).tty
                    .mouse_scrolling = false;
                (*c).tty
                    .mouse_slider_mpos = -1;
                (*c).tty
                    .mouse_last_pane = -1;
                let modal_pane = &*modal_pointer;
                if modal_pane
                    .flags
                    .contains(PaneFlags::CLOSEONCLICK)
                    && (event_type == KeyType::MouseDown
                        || event_type == KeyType::SecondClick
                        || event_type == KeyType::TripleClick)
                {
                    server_kill_pane(modal_pointer);
                }
                return Key::UNKNOWN;
            }
        }
        server_client_update_scrollbar_hover(&*c, event_type, px as i32, py as i32);
        if !modal_drag {
            if event_type == KeyType::MouseDrag && !lwp.is_null() {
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
            crate::log_debug!("mouse {x},{y} on empty area");
        } else {
            if !modal_drag {
                (loc, sl_mpos) = server_client_check_mouse_in_pane(wp, px as i32, py as i32);
            }
            if loc == MouseLocation::Pane {
                crate::log_debug!(
                    "mouse {x},{y} on pane %{}",
                    (*wp)
                        .id
                        .get()
                );
            } else if loc == MouseLocation::Border {
                if let Some(range) = window_pane_status_get_range(wp, px, py) {
                    n = range.range_argument;
                    loc = MouseLocation::try_from((MouseLocation::Control0 as u32) + n)
                        .expect("control ranges are 0-9");
                }
                crate::log_debug!(
                    "mouse on pane %{} border",
                    (*wp)
                        .id
                        .get()
                );
            } else if loc == MouseLocation::ScrollbarUp
                || loc == MouseLocation::ScrollbarSlider
                || loc == MouseLocation::ScrollbarDown
            {
                crate::log_debug!(
                    "mouse on pane %{} scrollbar",
                    (*wp)
                        .id
                        .get()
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
        server_client_update_scrollbar_hover(&*c, event_type, -1, -1);
    }
    let event_pane = match u32::try_from((*m).pane_id) {
        Ok(pane_id) => Some(PaneId::new(pane_id)),
        Err(_) => None,
    };
    if event_type == KeyType::MouseDown
        || event_type == KeyType::SecondClick
        || event_type == KeyType::TripleClick
    {
        if event_type != KeyType::MouseDown
            && ((*m).button != (*c).click_button
                || Some(loc) != (*c).click_location
                || event_pane != (*c).click_pane)
        {
            event_type = KeyType::MouseDown;
            crate::log_debug!("click sequence reset at {x},{y}");
            (*c).flags
                .remove(ClientFlags::TRIPLE_CLICK);
            (*c).flags
                .insert(ClientFlags::DOUBLE_CLICK);
        }
        if event_type != KeyType::TripleClick && KEYC_CLICK_TIMEOUT != 0 {
            (*c).click_event = *m;
            (*c).click_button = (*m).button;
            (*c).click_location = Some(loc);
            (*c).click_pane = event_pane;
            crate::log_debug!("click timer started");
            core.try_arm(
                deadline_owner,
                DeadlineKind::ClientClick,
                (*c).click_deadline_order
                    .expect("client missing click deadline order"),
                Instant::now() + Duration::from_millis(KEYC_CLICK_TIMEOUT),
            )
            .unwrap_or_else(|_| crate::fatalx!("client click deadline registration failed"));
        }
    }
    key = Key::UNKNOWN;
    if event_type != KeyType::MouseDrag
        && event_type != KeyType::WheelUp
        && event_type != KeyType::WheelDown
        && event_type != KeyType::DoubleClick
        && event_type != KeyType::TripleClick
        && (*c)
            .tty
            .mouse_drag_flag
            != 0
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
        event_type = KeyType::MouseDragEnd;
        (*c).tty
            .mouse_drag_flag = 0;
        (*c).tty
            .mouse_slider_mpos = -1;
        (*c).tty
            .mouse_last_pane = -1;
    }
    if event_type == KeyType::MouseMove && loc == MouseLocation::Pane {
        key = Key::MOUSEMOVE_PANE;
        let active_pointer = {
            let window = &*w;
            window.active()
        };
        let session = &*s;
        let model = session.model();
        let owner = session.option_owner();
        if !wp.is_null()
            && wp != active_pointer
            && option_number(model.state(), owner, b"focus-follows-mouse") != 0
        {
            window_redraw_active_switch(w, wp);
            window_set_active_pane(w, wp, 1);
            server_redraw_window_borders(w);
            server_status_window(w);
        }
    }
    if event_type == KeyType::MouseDrag {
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
            == 0
        {
            (*c).tty
                .mouse_drag_x = px;
            (*c).tty
                .mouse_drag_y = py;
        }
        (*c).tty
            .mouse_drag_flag = (b & MOUSE_MASK_BUTTONS) as i32 + 1;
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
            if (*m).status_at == 0 {
                (*c).tty
                    .mouse_slider_mpos = (sl_mpos + (*m).status_lines) as i32;
            } else {
                (*c).tty
                    .mouse_slider_mpos = sl_mpos as i32;
            }
        }
    }
    if key == Key::UNKNOWN {
        if b & MOUSE_MASK_BUTTONS == MOUSE_BUTTON_1 {
            bn = 1;
        } else if b & MOUSE_MASK_BUTTONS == MOUSE_BUTTON_2 {
            bn = 2;
        } else if b & MOUSE_MASK_BUTTONS == MOUSE_BUTTON_3 {
            bn = 3;
        } else if b & MOUSE_MASK_BUTTONS == MOUSE_BUTTON_6 {
            bn = 6;
        } else if b & MOUSE_MASK_BUTTONS == MOUSE_BUTTON_7 {
            bn = 7;
        } else if b & MOUSE_MASK_BUTTONS == MOUSE_BUTTON_8 {
            bn = 8;
        } else if b & MOUSE_MASK_BUTTONS == MOUSE_BUTTON_9 {
            bn = 9;
        } else if b & MOUSE_MASK_BUTTONS == MOUSE_BUTTON_10 {
            bn = 10;
        } else if b & MOUSE_MASK_BUTTONS == MOUSE_BUTTON_11 {
            bn = 11;
        } else {
            bn = 0;
        }
        key = Key::from(
            (event_type as u64) << 32
                | (bn as u64) << KEYC_MOUSE_BUTTON_SHIFT
                | (loc as u64) << KEYC_MOUSE_LOCATION_SHIFT,
        );
    }
    if b & MOUSE_MASK_META != 0 {
        key |= KeyModifiers::META;
    }
    if b & MOUSE_MASK_CTRL != 0 {
        key |= KeyModifiers::CTRL;
    }
    if b & MOUSE_MASK_SHIFT != 0 {
        key |= KeyModifiers::SHIFT;
    }
    if log_get_level() != 0 {
        crate::log_debug!("mouse key is {}", LogBytes(&key.name(true)));
    }
    key
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TtyClientUpdate {
    ThemeColours,
    SessionTheme,
    FocusIn,
    FocusOut,
}

/// Applies a client-level consequence of terminal input by stable identity.
///
/// Focus-in rechecks the client after notification dispatch because a hook may
/// have removed it.
pub(crate) unsafe fn server_client_update_from_tty(
    core: &CoreState,
    client_key: ClientKey,
    update: TtyClientUpdate,
) {
    let Some(client_pointer) = core.with_registry_mut(|registry| {
        registry
            .client_mut(client_key)
            .map(ptr::from_mut)
    }) else {
        return;
    };
    match update {
        TtyClientUpdate::ThemeColours => server_client_update_theme_colours(client_pointer),
        TtyClientUpdate::SessionTheme => session_theme_changed((*client_pointer).session()),
        TtyClientUpdate::FocusIn => {
            let client = &mut *client_pointer;
            client
                .flags
                .insert(ClientFlags::FOCUSED);
            events_fire(Notification::ClientFocusIn(NotificationData::for_client(client)));
            let Some(client_pointer) = core.with_registry_mut(|registry| {
                registry
                    .client_mut(client_key)
                    .map(ptr::from_mut)
            }) else {
                return;
            };
            let session = &*(*client_pointer).session();
            let current = &*session.current();
            window_update_focus(current.window());
        }
        TtyClientUpdate::FocusOut => {
            let client = &mut *client_pointer;
            client
                .flags
                .remove(ClientFlags::FOCUSED);
            let session = &*client.session();
            let current = &*session.current();
            window_update_focus(current.window());
            events_fire(Notification::ClientFocusOut(NotificationData::for_client(client)));
        }
    }
}

unsafe fn server_client_update_latest(client: &mut Client) {
    let session_pointer = client.session();
    if session_pointer.is_null() {
        return;
    }
    let session = &*session_pointer;
    let current_winlink = &*session.current();
    let window_pointer = current_winlink.window();
    let window = &mut *window_pointer;
    if window.latest == client.model_key {
        return;
    }
    window.latest = client.model_key;
    let (core, _) = client.registry_identity();
    let owner = OptionOwner::Window(
        current_winlink
            .window_key()
            .expect("current winlink has no window key"),
    );
    if option_number(core.state(), owner, b"window-size") == WINDOW_SIZE_LATEST as i64 {
        recalculate_size(window_pointer, 0);
    }
    events_fire(Notification::ClientActive(NotificationData::for_client(client)));
}
unsafe fn server_client_repeat_time(client: &Client, binding: &KeyBinding) -> u32 {
    if !binding.repeat() {
        return 0;
    }
    let core = client
        .core_handle
        .expect("attached client has no core owner");
    let owner = OptionOwner::Session(
        client
            .session_key()
            .expect("attached client has no session key"),
    );
    let mut repeat = option_number(core.state(), owner, b"repeat-time") as u32;
    if repeat == 0 {
        return 0;
    }
    if !client
        .flags
        .intersects(ClientFlags::REPEAT)
        || binding.key() != client.last_key
    {
        let initial = option_number(core.state(), owner, b"initial-repeat-time") as u32;
        if initial != 0 {
            repeat = initial;
        }
    }
    repeat
}
unsafe fn server_client_handle_dead_key(pane: *mut Pane, key: Key) -> bool {
    if pane.is_null()
        || !(*pane)
            .flags
            .contains(PaneFlags::EXITED)
        || key.is_mouse()
        || key.is_paste()
    {
        return false;
    }
    let pane_ref = &*pane;
    let model = pane_ref.model();
    let pane_key = pane_ref.model_key();
    let remain_on_exit = option_number(model.state(), OptionOwner::Pane(pane_key), b"remain-on-exit");
    if remain_on_exit != 3 && remain_on_exit != 4 {
        return false;
    }
    model
        .state()
        .with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("registered pane disappeared")
                .options
                .set_number(b"remain-on-exit", 0);
        });
    server_destroy_pane(pane, false);
    true
}
unsafe fn server_client_key_callback(
    item: QueueItemId,
    mut event: KeyEvent,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut c = match event.client {
        Some(client_key) => io
            .core()
            .with_registry_mut(|registry| {
                registry
                    .client_mut(client_key)
                    .map(ptr::from_mut)
            })
            .unwrap_or(ptr::null_mut()),
        None => io
            .core()
            .queue_item(item)
            .client(),
    };
    if c.is_null() {
        return Ok(CmdFlow::Normal);
    }
    let mut key: Key = event.key;
    let mut m: *mut MouseEvent = &raw mut event.m;
    let mut s: *mut Session = ptr::null_mut();
    let mut wl: *mut WinLink = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut table: Option<KeyTableRef> = None;
    let mut first: Option<KeyTableRef> = None;
    let mut binding: Option<KeyBinding> = None;
    let mut repeat: u32 = 0;
    let mut flags = ClientFlags::empty();
    let mut prefix_delay: u64 = 0;
    let mut target = FindState::default();
    let mut key0 = Key::default();
    let mut prefix = Key::default();
    let mut prefix2 = Key::default();
    s = (*c).session();
    '_out: {
        if !(s.is_null()
            || (*c)
                .flags
                .intersects(ClientFlags::UNATTACHED))
        {
            let session = &*s;
            let session_owner = OptionOwner::Session(
                (*c).session_key()
                    .expect("attached client has no session key"),
            );
            wl = session.current();
            (*c).last_activity_time = (*c).activity_time;
            if gettimeofday(&raw mut (*c).activity_time, NULL) != 0 {
                crate::fatal!(nix::errno::Errno::last(), "gettimeofday failed");
            }
            session_update_activity(s, &raw mut (*c).activity_time);
            (*m).valid = false;
            if key == Key::MOUSE || key == Key::DOUBLECLICK {
                if (*c)
                    .flags
                    .intersects(ClientFlags::READ_ONLY)
                {
                    break '_out;
                } else {
                    key = server_client_check_mouse(c, &mut event);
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
                            event.key = key;
                        }
                    }
                }
            }
            if !key.is_mouse() || cmd_find_from_mouse(&mut target, m, FindFlags::empty()) != 0 {
                cmd_find_from_client(&mut target, c, FindFlags::empty());
            }
            wp = target.pane();
            '_forward_key: {
                if !(key.is_mouse() && option_number(io.core(), session_owner, b"mouse") == 0) {
                    if !server_client_is_bracket_paste(&mut *c, key) {
                        if !(!key.is_mouse()
                            && key != Key::FOCUS_IN
                            && key != Key::FOCUS_OUT
                            && !key.has(KeyModifiers::SENT)
                            && server_client_is_assume_paste(&mut *c))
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
                                    .current_mode_id()
                                    .is_none()
                            {
                                break '_forward_key;
                            } else if key == Key::FOCUS_IN || key == Key::FOCUS_OUT {
                                break '_forward_key;
                            } else {
                                let client_table = (*c)
                                    .key_table_ref()
                                    .expect("active client has a key table");
                                if server_client_is_default_key_table(c, client_table.table())
                                    && !wp.is_null()
                                    && let Some(mode_id) = (*wp).current_mode_id()
                                {
                                    let mode_table = io
                                        .core()
                                        .with_mode(mode_id, |mode| mode.key_table())
                                        .flatten();
                                    if let Some(name) = mode_table {
                                        table = Some(
                                            KeyTableRef::lookup(name.to_bytes(), true)
                                                .expect("created mode key table should exist"),
                                        );
                                    } else {
                                        table = Some(client_table);
                                    }
                                } else {
                                    table = Some(client_table);
                                }
                                first = table.clone();
                                loop {
                                    let selected_table = table
                                        .as_ref()
                                        .expect("key table was selected");
                                    let key_table = selected_table.table();
                                    prefix =
                                        Key::from(option_number(io.core(), session_owner, b"prefix") as u64);
                                    prefix2 =
                                        Key::from(option_number(io.core(), session_owner, b"prefix2") as u64);
                                    key0 = key.base_with_modifiers();
                                    if (key0 == prefix.base_with_modifiers()
                                        || key0 == prefix2.base_with_modifiers())
                                        && key_table.name() != b"prefix"
                                    {
                                        server_client_use_key_table(c, Some(b"prefix"));
                                        server_status_client(c);
                                        break '_out;
                                    } else {
                                        flags = (*c).flags;
                                        loop {
                                            if wp.is_null() {
                                                crate::log_debug!(
                                                    "key table {} (no pane)",
                                                    LogBytes(key_table.name()),
                                                );
                                            } else {
                                                crate::log_debug!(
                                                    "key table {} (pane %{})",
                                                    LogBytes(key_table.name()),
                                                    (*wp)
                                                        .id
                                                        .get(),
                                                );
                                            }
                                            if (*c)
                                                .flags
                                                .intersects(ClientFlags::REPEAT)
                                            {
                                                crate::log_debug!("currently repeating");
                                            }
                                            binding = key_table.binding_cloned(key0);
                                            prefix_delay =
                                                option_number(io.core(), OptionOwner::Global, b"prefix-timeout")
                                                    as u64;
                                            if prefix_delay > 0
                                                && key_table.name() == b"prefix"
                                                && server_client_key_table_activity_diff(&*c) > prefix_delay
                                            {
                                                if binding.is_some()
                                                    && (*c)
                                                        .flags
                                                        .intersects(ClientFlags::REPEAT)
                                                    && binding
                                                        .as_ref()
                                                        .expect("binding was checked above")
                                                        .repeat()
                                                {
                                                    crate::log_debug!(
                                                        "prefix timeout ignored, repeat is active"
                                                    );
                                                } else {
                                                    crate::log_debug!("prefix timeout exceeded");
                                                    server_client_use_key_table(c, None);
                                                    table = (*c).key_table_ref();
                                                    first = table.clone();
                                                    server_status_client(c);
                                                    break;
                                                }
                                            }
                                            if let Some(binding) = binding.as_ref() {
                                                if (*c)
                                                    .flags
                                                    .intersects(ClientFlags::REPEAT)
                                                    && !binding.repeat()
                                                {
                                                    crate::log_debug!(
                                                        "found in key table {} (not repeating)",
                                                        LogBytes(key_table.name()),
                                                    );
                                                    server_client_use_key_table(c, None);
                                                    table = (*c).key_table_ref();
                                                    first = table.clone();
                                                    (*c).flags
                                                        .remove(ClientFlags::REPEAT);
                                                    server_status_client(c);
                                                    break;
                                                } else {
                                                    crate::log_debug!(
                                                        "found in key table {}",
                                                        LogBytes(key_table.name()),
                                                    );
                                                    repeat = server_client_repeat_time(&*c, binding);
                                                    if repeat != 0 {
                                                        (*c).flags
                                                            .insert(ClientFlags::REPEAT);
                                                        (*c).last_key = binding.key();
                                                        let (core, key) = server_client_core(&*c);
                                                        core.try_arm(
                                                            DeadlineOwner::Client(key),
                                                            DeadlineKind::ClientKeyRepeat,
                                                            (*c).repeat_deadline_order
                                                                .expect("client missing repeat deadline order"),
                                                            Instant::now()
                                                                + Duration::from_millis(u64::from(repeat)),
                                                        )
                                                        .unwrap_or_else(|_| {
                                                            crate::fatalx!(
                                                                "client repeat deadline registration failed"
                                                            )
                                                        });
                                                    } else {
                                                        (*c).flags
                                                            .remove(ClientFlags::REPEAT);
                                                        server_client_use_key_table(c, None);
                                                    }
                                                    server_status_client(c);
                                                    key_bindings_dispatch(
                                                        binding,
                                                        Some(item),
                                                        c,
                                                        Some(&event),
                                                        &raw mut target,
                                                    );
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
                                                crate::log_debug!(
                                                    "not found in key table {}",
                                                    LogBytes(key_table.name()),
                                                );
                                                if !server_client_is_default_key_table(c, key_table)
                                                    || (*c)
                                                        .flags
                                                        .intersects(ClientFlags::REPEAT)
                                                {
                                                    crate::log_debug!("trying in root table");
                                                    server_client_use_key_table(c, None);
                                                    table = (*c).key_table_ref();
                                                    if (*c)
                                                        .flags
                                                        .intersects(ClientFlags::REPEAT)
                                                    {
                                                        first = table.clone();
                                                    }
                                                    (*c).flags
                                                        .remove(ClientFlags::REPEAT);
                                                    server_status_client(c);
                                                    break;
                                                } else {
                                                    if !(!first
                                                        .as_ref()
                                                        .expect("first key table was selected")
                                                        .ptr_eq(selected_table)
                                                        && !flags.intersects(ClientFlags::REPEAT))
                                                    {
                                                        break '_forward_key;
                                                    }
                                                    server_client_use_key_table(c, None);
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
                    if (*c)
                        .flags
                        .intersects(ClientFlags::READ_ONLY)
                    {
                        break '_out;
                    } else {
                        if !event
                            .bytes
                            .is_empty()
                        {
                            window_pane_paste(
                                wp,
                                key,
                                event
                                    .bytes
                                    .as_ptr()
                                    .cast(),
                                event
                                    .bytes
                                    .len(),
                            );
                        }
                        key = Key::NONE;
                        break '_out;
                    }
                }
            }
            if !server_client_handle_dead_key(wp, key) {
                if !(*c)
                    .flags
                    .intersects(ClientFlags::READ_ONLY)
                {
                    if !wp.is_null() {
                        window_pane_key(wp, c, s, wl, key, m);
                    }
                }
            }
        }
    }
    if !s.is_null() && key != Key::FOCUS_OUT {
        server_client_update_latest(&mut *c);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn server_client_handle_menu_key(client_pointer: *mut Client, event: &mut KeyEvent) -> bool {
    let client = &*client_pointer;
    let session = &*client.session();
    let current_winlink = &*session.current();
    let window = current_winlink.window();
    let mut new_event = event.clone();
    let mut m: *mut MouseEvent = ptr::null_mut();
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let menu = match (&mut *window)
        .menu
        .as_deref_mut()
    {
        Some(menu) => ptr::from_mut(menu),
        None => return false,
    };
    if event
        .key
        .is_mouse()
    {
        m = &raw mut new_event.m;
        (*m).status_at = status_at_line(client_pointer);
        (*m).status_lines = status_line_size(client_pointer);
        tty_window_offset(&raw mut (*client_pointer).tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
        // A terminal mouse report can reach u32::MAX before viewport translation.
        (*m).x = (*m)
            .x
            .wrapping_add(ox);
        if (*m).status_at == 0 {
            if (*m).y < (*m).status_lines {
                (*m).y = u32::MAX;
                (*m).x = (*m).y;
            } else {
                (*m).y = ((*m).y - (*m).status_lines).wrapping_add(oy);
            }
        } else if (*m).status_at > 0 && (*m).y >= (*m).status_at as u32 {
            (*m).y = u32::MAX;
            (*m).x = (*m).y;
        } else {
            (*m).y = (*m)
                .y
                .wrapping_add(oy);
        }
    }
    if menu_key(client_pointer, menu, &mut new_event) == 1 {
        menu_close(window);
    }
    true
}
/// Handles or queues one owned key event for a registered client.
pub(crate) unsafe fn server_client_handle_key(
    core: &CoreState,
    client_key: ClientKey,
    mut event: KeyEvent,
    after: Option<QueueItemId>,
) -> Option<QueueItemId> {
    let client_pointer = core.with_registry_mut(|registry| {
        registry
            .client_mut(client_key)
            .map(ptr::from_mut)
    })?;
    let session_pointer = (*client_pointer).session();
    let mut pane = ptr::null_mut();
    if session_pointer.is_null()
        || (*client_pointer)
            .flags
            .intersects(ClientFlags::UNATTACHED)
    {
        return None;
    }
    if event.key == Key::REPORT_LIGHT_THEME {
        server_client_report_theme(client_pointer, ClientTheme::THEME_LIGHT);
        return None;
    }
    if event.key == Key::REPORT_DARK_THEME {
        server_client_report_theme(client_pointer, ClientTheme::THEME_DARK);
        return None;
    }
    if !(*client_pointer)
        .flags
        .intersects(ClientFlags::READ_ONLY)
    {
        if (*client_pointer)
            .message_string
            .is_some()
        {
            if (*client_pointer).message_ignore_keys {
                return None;
            }
            status_message_clear(client_pointer);
        }
        if let Some(overlay_pointer) = (&mut *client_pointer).overlay_pointer() {
            match PopupState::handle_key(client_pointer, overlay_pointer, &mut event) {
                0 => return None,
                1 => {
                    server_client_clear_overlay(client_pointer);
                    return None;
                }
                _ => {}
            }
        }
        server_client_clear_overlay(client_pointer);
        let session = &*session_pointer;
        let current_winlink = &*session.current();
        let window = &*current_winlink.window();
        pane = window.active();
        if server_client_handle_dead_key(pane, event.key) {
            return None;
        }
        if !pane.is_null()
            && {
                let pane_ref = &*pane;
                let window = &*pane_ref.window();
                pane == window.modal()
            }
            && (*pane)
                .flags
                .contains(PaneFlags::CLOSEONCANCEL)
            && (event.key == Key::from_char('\u{1b}') || event.key == Key::from_char('c') | KeyModifiers::CTRL)
        {
            server_kill_pane(pane);
            return None;
        }
        if !pane.is_null()
            && (*pane)
                .flags
                .contains(PaneFlags::CAPTUREALLKEYS)
            && (*pane)
                .current_mode_id()
                .is_none()
            && !event
                .key
                .is_mouse()
        {
            if !(*pane)
                .flags
                .contains(PaneFlags::EXITED)
            {
                let session = &*session_pointer;
                window_pane_key(
                    pane,
                    client_pointer,
                    session_pointer,
                    session.current(),
                    event.key,
                    &raw mut event.m,
                );
                return None;
            }
        }
        if server_client_handle_menu_key(client_pointer, &mut event) {
            return None;
        }
        if (*client_pointer)
            .prompt
            .is_some()
        {
            let (core, client_key) = server_client_core(&*client_pointer);
            match core
                .state()
                .handle_status_prompt_key(client_key, event.key, &raw mut event.m)
            {
                PromptKeyResult::PROMPT_KEY_HANDLED | PromptKeyResult::PROMPT_KEY_CLOSE => {
                    return None;
                }
                PromptKeyResult::PROMPT_KEY_NOT_HANDLED | PromptKeyResult::PROMPT_KEY_MOVE | _ => {}
            }
        }
        let session = &*session_pointer;
        let current_winlink = &*session.current();
        let window_pointer = current_winlink.window();
        let window = &*window_pointer;
        pane = window.active();
        if pane.is_null() || window_pane_has_prompt(pane) == 0 {
            pane = crate::mux::window::window_pane_first(window_pointer);
            while !pane.is_null() {
                if window_pane_has_prompt(pane) != 0 && window_pane_is_visible(pane) != 0 {
                    break;
                }
                pane = crate::mux::window::window_pane_next(window_pointer, pane);
            }
        }
        if !pane.is_null() && window_pane_has_prompt(pane) != 0 && window_pane_is_visible(pane) != 0 {
            match window_pane_prompt_key(pane, client_pointer, event.key, &raw mut event.m) {
                PromptKeyResult::PROMPT_KEY_HANDLED
                | PromptKeyResult::PROMPT_KEY_CLOSE
                | PromptKeyResult::PROMPT_KEY_MOVE => return None,
                PromptKeyResult::PROMPT_KEY_NOT_HANDLED => {
                    if event
                        .key
                        .is_mouse()
                    {
                        return None;
                    }
                }
                _ => {}
            }
        }
    }
    if after.is_some() {
        event.client = Some(client_key);
    }
    let item = cmdq_get_callback(c"server_client_key_callback".as_ptr(), move |item, io| {
        server_client_key_callback(item, event, io)
    });
    if let Some(after) = after {
        return Some(core.insert_after(after, item));
    }
    Some(core.append(client_pointer, item))
}
pub(crate) fn server_client_dispatch_tty(driver: &mut crate::app::driver::RoleDriver) {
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
        let client_pointer = server_clients!(snapshot)
            .into_iter()
            .find(|&client_pointer| {
                let client = &*client_pointer;
                let native_tty = &*client
                    .tty
                    .native;
                native_tty.source == Some(source)
            });
        let Some(client_pointer) = client_pointer else {
            return;
        };
        let tty = &raw mut (*client_pointer).tty;
        match event {
            TtyDriverEvent::Input {
                bytes,
                ..
            } => {
                if crate::terminal::tty_keys::tty_keys_feed(tty, &bytes).is_err() {
                    crate::fatalx!("out of memory");
                }
            }
            TtyDriverEvent::Ack {
                bytes,
                ..
            } => {
                if (*client_pointer).redraw != 0 {
                    (*client_pointer).redraw = (*client_pointer)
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
                        server_client_lost(client_pointer);
                    }
                }
            }
        }
    });
}

pub(crate) unsafe fn server_client_loop(driver: &mut crate::app::driver::RoleDriver) {
    driver.dispatch_deadline_turn(|io, due| unsafe {
        match due.owner {
            crate::runtime::deadline::DeadlineOwner::Tty {
                resource,
                epoch,
            } => {
                for client in server_clients!(snapshot) {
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
                }
            }
            crate::runtime::deadline::DeadlineOwner::Input(_) => {
                input_handle_deadline(io.core_handle(), due);
            }
            DeadlineOwner::Client(key) => {
                let client = io
                    .core_handle()
                    .with_registry(|registry| {
                        registry
                            .client(key)
                            .map(|client| ptr::from_ref(client).cast_mut())
                    });
                if let Some(client) = client {
                    match due.kind {
                        DeadlineKind::ClientOverlay
                        | DeadlineKind::ClientKeyRepeat
                        | DeadlineKind::ClientClick
                        | DeadlineKind::ClientExit => server_client_handle_deadline(client, due),
                        DeadlineKind::ClientStatus | DeadlineKind::ClientMessage => {
                            status_handle_deadline(client, due)
                        }
                        DeadlineKind::ClientFormatCycle => crate::format::format_handle_cycle_due(client, due),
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
                            .map(|session| session as *mut Session)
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
                            .map(|window| window as *mut Window)
                    });
                if let Some(window) = window {
                    match due.kind {
                        DeadlineKind::WindowSilenceAlert => {
                            crate::mux::alerts::alerts_handle_silence_due(window, due)
                        }
                        // SAFETY: the registry owns this window throughout deadline dispatch.
                        DeadlineKind::WindowName => crate::mux::names::names_handle_due(&*window, due),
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
                            .map(|pane| pane as *mut Pane)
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
                crate::mux::alerts::alerts_handle_dispatch_due(io.core_handle(), due);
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
                let mode = io
                    .core()
                    .with_registry(|registry| {
                        registry
                            .pane(key)
                            .and_then(|pane| pane.mode_id(instance))
                    });
                if let Some(mode) = mode {
                    match due.kind {
                        DeadlineKind::WindowClock => {
                            crate::ui::window_clock::window_clock_handle_deadline(io.core(), mode, due)
                        }
                        DeadlineKind::DisplayPanes => {
                            crate::ui::window_panes::window_panes_handle_deadline(io.core(), mode, due)
                        }
                        DeadlineKind::CopyDrag | DeadlineKind::CopyRefresh => {
                            crate::ui::window_copy::window_copy_handle_deadline(io.core(), mode, due)
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    });
    let mut window_pointer = windows_first();
    while !window_pointer.is_null() {
        server_client_check_window_resize(window_pointer);
        window_pointer = windows_next(window_pointer);
    }
    window_pointer = windows_first();
    while !window_pointer.is_null() {
        let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
        while !pane_pointer.is_null() {
            if (*pane_pointer)
                .flags
                .contains(PaneFlags::STYLECHANGED)
            {
                if let Some(mode_id) = (*pane_pointer).current_mode_id() {
                    let core = (*pane_pointer)
                        .model()
                        .state();
                    core.with_mode(mode_id, |mode| mode.style_changed());
                }
            }
            pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
        }
        window_pointer = windows_next(window_pointer);
    }
    for client_pointer in server_clients!(snapshot) {
        if (*client_pointer)
            .flags
            .contains(ClientFlags::TERMINAL)
        {
            match tty_drive(&raw mut (*client_pointer).tty, driver) {
                crate::terminal::tty::TtyDriveOutcome::Suspended => {
                    (*client_pointer)
                        .flags
                        .insert(ClientFlags::SUSPENDED);
                    let client = &mut *client_pointer;
                    let native_tty = &mut *client
                        .tty
                        .native;
                    if let Some(command) = native_tty
                        .pending_lock
                        .take()
                    {
                        let _ = (*client_pointer).send(&mut *server_proc(), MessageType::MSG_LOCK, &command);
                    } else {
                        let _ = (*client_pointer).send(&mut *server_proc(), MessageType::MSG_SUSPEND, &[]);
                    }
                }
                crate::terminal::tty::TtyDriveOutcome::Closed {
                    notify_peer,
                } => {
                    if notify_peer {
                        let _ = (*client_pointer).send(&mut *server_proc(), MessageType::MSG_EXITED, &[]);
                    }
                    if (*client_pointer)
                        .flags
                        .contains(ClientFlags::DEAD)
                    {
                        server_client_lost_finish(client_pointer);
                        continue;
                    }
                }
                crate::terminal::tty::TtyDriveOutcome::None => {}
            }
        }
        server_client_check_exit(client_pointer, false);
        let client = &*client_pointer;
        let has_current = if client
            .session()
            .is_null()
        {
            false
        } else {
            let session = &*client.session();
            !session
                .current()
                .is_null()
        };
        if has_current {
            server_client_check_modes(&*client_pointer);
            server_client_check_redraw(client_pointer);
            server_client_reset_state(client_pointer);
            if (*client_pointer)
                .flags
                .contains(ClientFlags::TERMINAL)
                && !(*client_pointer)
                    .flags
                    .contains(ClientFlags::CONTROL)
            {
                tty_submit_output(&raw mut (*client_pointer).tty);
            }
        }
    }
    window_pointer = windows_first();
    while !window_pointer.is_null() {
        let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
        while !pane_pointer.is_null() {
            if crate::mux::window::window_pane_fd(pane_pointer).is_some() {
                server_client_check_pane_resize(pane_pointer);
                server_client_check_pane_buffer(pane_pointer);
            }
            (*pane_pointer)
                .flags
                .remove(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR | PaneFlags::ACTIVITY);
            pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
        }
        check_window_name(window_pointer);
        window_pointer = windows_next(window_pointer);
    }
    window_pointer = windows_first();
    while !window_pointer.is_null() {
        let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
        while !pane_pointer.is_null() {
            window_pane_send_theme_update(pane_pointer);
            pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
        }
        window_pointer = windows_next(window_pointer);
    }
}
unsafe fn server_client_check_window_resize(window_pointer: *mut Window) {
    let window = &*window_pointer;
    if window.flags & WINDOW_RESIZE == 0 {
        return;
    }

    let mut winlink_pointer = window_winlinks_first(window_pointer);
    while !winlink_pointer.is_null() {
        let winlink = &*winlink_pointer;
        let session = &*winlink.session();
        if session.attached != 0 && session.current() == winlink_pointer {
            break;
        }
        winlink_pointer = window_winlinks_next(window_pointer, winlink_pointer);
    }
    if winlink_pointer.is_null() {
        return;
    }
    let window_id = window
        .id
        .get();
    let new_width = window.new_sx;
    let new_height = window.new_sy;
    let new_xpixel = window.new_xpixel as i32;
    let new_ypixel = window.new_ypixel as i32;
    crate::log_debug!("server_client_check_window_resize: resizing window @{window_id}");
    resize_window(window_pointer, new_width, new_height, new_xpixel, new_ypixel);
}
unsafe fn server_client_handle_resize_due(pane_pointer: *mut Pane, due: DueDeadline) {
    let pane = &*pane_pointer;
    let Some(key) = pane.key else {
        return;
    };
    if due.owner != DeadlineOwner::Pane(key) || due.kind != DeadlineKind::PaneResize {
        return;
    }
    crate::log_debug!(
        "server_client_handle_resize_due: %{} resize timer expired",
        pane.id
            .get()
    );
}
unsafe fn server_client_check_pane_resize(pane_pointer: *mut Pane) {
    let mut delay = Duration::from_millis(250);
    let pane = &*pane_pointer;
    if !pane.has_pending_resizes() {
        return;
    }
    let model = pane.model();
    let key = pane
        .key
        .expect("registered pane has no model key");
    let owner = DeadlineOwner::Pane(key);
    if model.is_armed(owner, DeadlineKind::PaneResize) {
        return;
    }
    crate::log_debug!(
        "server_client_check_pane_resize: %{} needs to be resized",
        pane.id
            .get()
    );
    for resize in pane.pending_resizes() {
        let (old_width, old_height) = resize.old_size();
        let (width, height) = resize.size();
        crate::log_debug!("queued resize: {old_width}x{old_height} -> {width}x{height}");
    }

    let (resize, needs_follow_up) = (&mut *pane_pointer)
        .take_pending_resize()
        .expect("pending resize disappeared");
    let (width, height) = resize.size();
    window_pane_send_resize(pane_pointer, width, height);
    if needs_follow_up {
        delay = Duration::from_millis(10);
    }
    let order = (*pane_pointer)
        .resize_deadline_order
        .expect("registered pane has no resize deadline order");
    if model
        .try_arm(owner, DeadlineKind::PaneResize, order, Instant::now() + delay)
        .is_err()
    {
        crate::fatalx!("out of memory");
    }
}
unsafe fn server_client_check_pane_buffer(pane_pointer: *mut Pane) {
    let pane = &*pane_pointer;
    let pane_id = pane
        .id
        .get();
    let base_offset = pane.base_offset;
    let mut minimum = pane
        .offset
        .used;
    let mut reads_blocked = true;
    let mut attached_clients = 0;
    if crate::mux::window::window_pane_pipe_fd(pane_pointer).is_some()
        && pane
            .pipe_offset
            .used
            < minimum
    {
        minimum = pane
            .pipe_offset
            .used;
    }

    for client_pointer in server_clients!(snapshot) {
        let client = &*client_pointer;
        if client
            .session()
            .is_null()
        {
            continue;
        }
        attached_clients += 1;
        if !client
            .flags
            .contains(ClientFlags::CONTROL)
        {
            reads_blocked = false;
            continue;
        }

        let (core, client_key) = server_client_core(client);
        let read_state = core
            .state()
            .control(client_key)
            .pane_offset(pane.id);
        if !read_state.blocked {
            reads_blocked = false;
        }
        let Some(mut offset) = read_state.offset else {
            continue;
        };

        let mut new_size = 0;
        window_pane_get_new_data(pane_pointer, &raw mut offset, &raw mut new_size);
        crate::log_debug!(
            "server_client_check_pane_buffer: {} has {} bytes used and {} left for %{}",
            LogBytes(client.name()),
            offset.used - base_offset,
            new_size,
            pane_id,
        );
        if offset.used < minimum {
            minimum = offset.used;
        }
    }
    if attached_clients == 0 {
        reads_blocked = false;
    }
    minimum -= base_offset;
    if minimum != 0 {
        crate::log_debug!(
            "server_client_check_pane_buffer: %{} has {} minimum (of {}) bytes used",
            pane_id,
            minimum,
            window_pane_input_len(pane_pointer),
        );
        window_pane_drain_input(pane_pointer, minimum);
        (*pane_pointer).base_offset += minimum;
    }
    crate::log_debug!(
        "server_client_check_pane_buffer: pane %{} is {}",
        pane_id,
        if reads_blocked { "off" } else { "on" },
    );
    crate::runtime::probe::observe_pane_maintenance(pane_id, attached_clients, reads_blocked, || {
        (
            window_pane_input_len(pane_pointer),
            crate::mux::window::window_pane_pipe_fd(pane_pointer).is_some(),
            crate::mux::window::window_pane_pipe_queue(pane_pointer),
        )
    });
    window_pane_set_read_enabled(pane_pointer, !reads_blocked);
}
unsafe fn server_client_prompt_cursor(
    client_pointer: *mut Client,
    pane_pointer: *mut Pane,
    mode: &mut ScreenMode,
) -> Option<(u32, u32)> {
    let tty = &raw mut (*client_pointer).tty;
    let pane = &*pane_pointer;
    let mut ox: u32 = 0;
    let mut oy: u32 = 0;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    if window_pane_has_prompt(pane_pointer) == 0 {
        return None;
    }
    mode.remove(ScreenMode::CURSOR);
    tty_window_offset(tty, &raw mut ox, &raw mut oy, &raw mut sx, &raw mut sy);
    let py = if status_at_line(client_pointer) == 0 {
        pane.yoff
    } else {
        pane.yoff + pane.sy as i32 - 1
    };
    let px = pane.xoff + pane.prompt_cx as i32;
    if px < ox as i32 || px > (ox + sx) as i32 || py < oy as i32 || py > (oy + sy) as i32 {
        return Some((0, 0));
    }
    let cursor_x = px as u32 - ox;
    let mut cursor_y = py as u32 - oy;
    let ranges = window_visible_ranges(pane_pointer, cursor_x as i32, cursor_y as i32, 1);
    if window_position_is_visible(&ranges, cursor_x) {
        if status_at_line(client_pointer) == 0 {
            cursor_y += status_line_size(client_pointer);
        }
        mode.insert(ScreenMode::CURSOR);
    }
    Some((cursor_x, cursor_y))
}
unsafe fn server_client_reset_state(client_pointer: *mut Client) {
    let tty = &raw mut (*client_pointer).tty;
    let session = &*(&*client_pointer).session();
    let current_winlink = &*session.current();
    let window_pointer = current_winlink.window();
    let window = &*window_pointer;
    let active_pane_pointer = window.active();
    let model = session.model();
    let session_owner = session.option_owner();
    let mut screen_pointer: *mut Screen = ptr::null_mut();
    let mut mode = ScreenMode::empty();
    let mut cursor_visible = false;
    let mut pane_mode = ScreenMode::empty();
    let mut cursor_x = 0;
    let mut cursor_y = 0;
    let mut offset_x = 0;
    let mut offset_y = 0;
    let mut width = 0;
    let mut height = 0;
    let mut prompt_active = false;
    if (&*client_pointer)
        .flags
        .intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED)
    {
        return;
    }
    let saved_block = (*tty).flags & TtyFlags::BLOCK;
    (*tty)
        .flags
        .remove(TtyFlags::BLOCK);
    if (&*client_pointer).has_overlay() {
        screen_pointer = server_client_overlay_screen(client_pointer, &raw mut cursor_x, &raw mut cursor_y);
    } else if let Some(menu) = (&mut *window_pointer)
        .menu
        .as_deref_mut()
    {
        let menu = ptr::from_mut(menu);
        menu_get_cursor(menu, &raw mut cursor_x, &raw mut cursor_y);
        screen_pointer = menu_screen(menu);
    } else if !active_pane_pointer.is_null()
        && (&*client_pointer)
            .prompt
            .is_none()
    {
        screen_pointer = (&*active_pane_pointer).screen();
    } else {
        screen_pointer = (*client_pointer)
            .status
            .active;
    }
    if !screen_pointer.is_null() {
        mode = (*screen_pointer).mode;
    }
    if log_get_level() != 0 {
        crate::log_debug!(
            "server_client_reset_state: client {} mode {mode}",
            LogBytes((&*client_pointer).name())
        );
    }
    tty_region_off(tty);
    tty_margin_off(tty);
    if (&*client_pointer)
        .prompt
        .is_some()
    {
        prompt_active = true;
        status_prompt_cursor(client_pointer, &raw mut cursor_x, &raw mut cursor_y);
    } else if !active_pane_pointer.is_null() && !(&*client_pointer).has_overlay() {
        if (*window_pointer)
            .menu
            .is_some()
        {
            tty_window_offset(tty, &raw mut offset_x, &raw mut offset_y, &raw mut width, &raw mut height);
            if cursor_x < offset_x
                || cursor_x >= offset_x + width
                || cursor_y < offset_y
                || cursor_y >= offset_y + height
            {
                mode.remove(ScreenMode::CURSOR);
            } else {
                cursor_x -= offset_x;
                cursor_y -= offset_y;
                if status_at_line(client_pointer) == 0 {
                    cursor_y += status_line_size(client_pointer);
                }
            }
            prompt_active = true;
        } else if let Some((prompt_x, prompt_y)) =
            server_client_prompt_cursor(client_pointer, active_pane_pointer, &mut mode)
        {
            cursor_x = prompt_x;
            cursor_y = prompt_y;
            prompt_active = true;
        }
        if !prompt_active {
            pane_mode = (*active_pane_pointer)
                .base
                .mode;
            tty_window_offset(tty, &raw mut offset_x, &raw mut offset_y, &raw mut width, &raw mut height);
            if (*active_pane_pointer).xoff + (*screen_pointer).cursor_x as i32 >= offset_x as i32
                && (*active_pane_pointer).xoff + (*screen_pointer).cursor_x as i32
                    <= offset_x as i32 + width as i32
                && (*active_pane_pointer).yoff + (*screen_pointer).cursor_y as i32 >= offset_y as i32
                && (*active_pane_pointer).yoff + (*screen_pointer).cursor_y as i32
                    <= offset_y as i32 + height as i32
            {
                cursor_visible = true;
                cursor_x =
                    ((*active_pane_pointer).xoff + (*screen_pointer).cursor_x as i32 - offset_x as i32) as u32;
                cursor_y =
                    ((*active_pane_pointer).yoff + (*screen_pointer).cursor_y as i32 - offset_y as i32) as u32;
                let ranges = window_visible_ranges(active_pane_pointer, cursor_x as i32, cursor_y as i32, 1);
                if !window_position_is_visible(&ranges, cursor_x) {
                    cursor_visible = false;
                }
                if window_pane_scrollbar_overlay_visible(active_pane_pointer) != 0 {
                    let mut scrollbar_width = (*active_pane_pointer)
                        .scrollbar_style
                        .scrollbar_width() as u32;
                    if scrollbar_width > (*active_pane_pointer).sx {
                        scrollbar_width = (*active_pane_pointer).sx;
                    }
                    if scrollbar_width != 0 && (*window_pointer).sb_pos == PANE_SCROLLBARS_LEFT {
                        if (*screen_pointer).cursor_x < scrollbar_width {
                            cursor_visible = false;
                        }
                    } else if scrollbar_width != 0
                        && (*screen_pointer).cursor_x >= (*active_pane_pointer).sx - scrollbar_width
                    {
                        cursor_visible = false;
                    }
                }
                if status_at_line(client_pointer) == 0 {
                    cursor_y += status_line_size(client_pointer);
                }
            }
            if !cursor_visible {
                mode.remove(ScreenMode::CURSOR);
            }
        }
    } else if screen_pointer.is_null() {
        mode.remove(ScreenMode::CURSOR);
    }
    if !pane_mode.contains(ScreenMode::SYNC) {
        crate::log_debug!("server_client_reset_state: cursor to {cursor_x},{cursor_y}");
        tty_cursor(tty, cursor_x, cursor_y);
    } else {
        mode.remove(ScreenMode::CURSOR_MODES);
        mode |= (*tty).mode & ScreenMode::CURSOR_MODES;
        screen_pointer = ptr::null_mut();
    }
    let mouse = option_number(model.state(), session_owner, b"mouse");
    let focus_follows_mouse = option_number(model.state(), session_owner, b"focus-follows-mouse");
    if mouse != 0 {
        if !(&*client_pointer).has_overlay()
            && (*window_pointer)
                .menu
                .is_none()
        {
            mode.remove(ScreenMode::ALL_MOUSE_MODES);
            let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
            while !pane_pointer.is_null() {
                let pane = &*pane_pointer;
                let screen = &*pane.screen();
                if screen
                    .mode
                    .contains(ScreenMode::MOUSE_ALL)
                {
                    mode.insert(ScreenMode::MOUSE_ALL);
                }
                pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
            }
        }
        if focus_follows_mouse != 0
            || (*window_pointer).sb == PANE_SCROLLBARS_MODAL
            || (*window_pointer).sb == PANE_SCROLLBARS_AUTOHIDE
        {
            mode.insert(ScreenMode::MOUSE_ALL);
        } else if !mode.contains(ScreenMode::MOUSE_ALL) {
            mode.insert(ScreenMode::MOUSE_BUTTON);
        }
    }
    if !(&*client_pointer).has_overlay() && prompt_active {
        mode.remove(ScreenMode::BRACKET_PASTE);
    }
    tty_update_mode(tty, mode, screen_pointer);
    tty_reset(tty);
    tty_sync_end(tty);
    (*tty).flags |= saved_block;
}
unsafe fn server_client_repeat_deadline(client_pointer: *mut Client) {
    if (*client_pointer)
        .flags
        .contains(ClientFlags::REPEAT)
    {
        server_client_set_key_table(client_pointer, ptr::null());
        (*client_pointer)
            .flags
            .remove(ClientFlags::REPEAT);
        server_status_client(client_pointer);
    }
}
unsafe fn server_client_click_deadline(client_pointer: *mut Client) {
    crate::log_debug!("click timer expired");
    if (*client_pointer)
        .flags
        .contains(ClientFlags::TRIPLE_CLICK)
    {
        let event = KeyEvent {
            key: Key::DOUBLECLICK,
            m: (*client_pointer).click_event,
            ..KeyEvent::default()
        };
        let (core, client) = server_client_core(&*client_pointer);
        let _ = server_client_handle_key(core.state(), client, event, None);
    }
    (*client_pointer)
        .flags
        .remove(ClientFlags::DOUBLE_CLICK | ClientFlags::TRIPLE_CLICK);
}
unsafe fn server_client_start_exit_timer(client: &Client) {
    let (core, key) = server_client_core(client);
    let owner = DeadlineOwner::Client(key);
    if !core.is_armed(owner, DeadlineKind::ClientExit) {
        core.try_arm(
            owner,
            DeadlineKind::ClientExit,
            client
                .exit_deadline_order
                .expect("client missing exit deadline order"),
            Instant::now() + Duration::from_secs(10),
        )
        .unwrap_or_else(|_| crate::fatalx!("client exit deadline registration failed"));
    }
}
unsafe fn server_client_exit_deadline(client_pointer: *mut Client) {
    if (*client_pointer)
        .flags
        .intersects(ClientFlags::DEAD | ClientFlags::SUSPENDED)
    {
        return;
    }
    if (*client_pointer)
        .flags
        .contains(ClientFlags::EXITED)
    {
        crate::log_debug!(
            "server_client_exit_timer: {} took too long to exit",
            LogBytes((*client_pointer).name())
        );
        server_client_lost(client_pointer);
    } else if (*client_pointer)
        .flags
        .contains(ClientFlags::EXIT)
    {
        crate::log_debug!(
            "server_client_exit_timer: {} took too long to flush",
            LogBytes((*client_pointer).name())
        );
        server_client_check_exit(client_pointer, true);
    }
}

pub(crate) unsafe fn server_client_handle_deadline(c: *mut Client, due: DueDeadline) {
    let (_, key) = server_client_core(&*c);
    assert_eq!(due.owner, DeadlineOwner::Client(key), "client deadline owner changed");
    match due.kind {
        DeadlineKind::ClientOverlay => server_client_clear_overlay(c),
        DeadlineKind::ClientKeyRepeat => server_client_repeat_deadline(c),
        DeadlineKind::ClientClick => server_client_click_deadline(c),
        DeadlineKind::ClientExit => server_client_exit_deadline(c),
        _ => panic!("unexpected client deadline kind: {:?}", due.kind),
    }
}

unsafe fn server_client_check_exit(client_pointer: *mut Client, force: bool) {
    if (*client_pointer)
        .flags
        .intersects(ClientFlags::DEAD | ClientFlags::EXITED)
    {
        return;
    }
    if !(*client_pointer)
        .flags
        .contains(ClientFlags::EXIT)
    {
        return;
    }
    if (*client_pointer)
        .flags
        .contains(ClientFlags::CONTROL)
    {
        let state = (*client_pointer)
            .control_state_mut()
            .expect("control client missing state");
        if force {
            state.discard_all();
        } else {
            state.discard();
            if !state.all_done() {
                server_client_start_exit_timer(&*client_pointer);
                return;
            }
        }
    }
    if !force {
        let (core, key) = server_client_core(&*client_pointer);
        for file in file_keys(core, FileScope::Client(key)) {
            if file_pending_bytes(core, file) != 0 {
                server_client_start_exit_timer(&*client_pointer);
                return;
            }
        }
    }
    (*client_pointer)
        .flags
        .insert(ClientFlags::EXITED);
    let (core, key) = server_client_core(&*client_pointer);
    core.disarm(DeadlineOwner::Client(key), DeadlineKind::ClientExit);
    server_client_start_exit_timer(&*client_pointer);
    match (*client_pointer).exit_type {
        ClientExitType::Return => {
            let exit_message = (*client_pointer)
                .exit_message
                .as_deref();
            let message_size = exit_message.map_or(0, |message| message.len() + 1);
            let mut data = Vec::new();
            if data
                .try_reserve_exact(size_of::<i32>() + message_size)
                .is_err()
            {
                crate::fatalx!("out of memory");
            }
            data.extend_from_slice(
                &(*client_pointer)
                    .retval
                    .to_ne_bytes(),
            );
            if let Some(exit_message) = exit_message {
                data.extend_from_slice(exit_message);
                data.push(0);
            }
            let _ = (*client_pointer).send(&mut *server_proc(), MessageType::MSG_EXIT, &data);
        }
        ClientExitType::Shutdown => {
            let _ = (*client_pointer).send(&mut *server_proc(), MessageType::MSG_SHUTDOWN, &[]);
        }
        ClientExitType::Detach => {
            let session_name = build_c_string_or_fatal(|message| message.bytes(&(*client_pointer).exit_session));
            let _ = (*client_pointer).send(
                &mut *server_proc(),
                (*client_pointer).exit_msgtype,
                session_name.as_bytes_with_nul(),
            );
        }
    };
}
fn server_client_handle_redraw_due(due: DueDeadline) {
    if due.owner != DeadlineOwner::Role || due.kind != DeadlineKind::Redraw {
        return;
    }
    crate::log_debug!("redraw timer fired");
}
unsafe fn server_client_check_modes(client: &Client) {
    let session = &*client.session();
    let current_winlink = &*session.current();
    let window_pointer = current_winlink.window();
    if client
        .flags
        .intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED)
    {
        return;
    }
    if !client
        .flags
        .contains(ClientFlags::REDRAW_STATUS)
    {
        return;
    }
    let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if let Some(mode_id) = (*pane_pointer).current_mode_id() {
            let core = client
                .core_handle
                .expect("registered client missing core handle")
                .state();
            core.with_mode(mode_id, |mode| mode.update());
        }
        pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
    }
}
unsafe fn server_client_any_pane_redraw(client: &Client) -> bool {
    let session = &*client.session();
    let current_winlink = &*session.current();
    let window_pointer = current_winlink.window();
    if client
        .flags
        .contains(ClientFlags::REDRAW_WINDOW)
    {
        return true;
    }
    let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
    while !pane_pointer.is_null() {
        if (*pane_pointer)
            .flags
            .intersects(PaneFlags::REDRAW | PaneFlags::REDRAWSCROLLBAR)
        {
            return true;
        }
        pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
    }
    false
}
unsafe fn server_client_check_redraw(client_pointer: *mut Client) {
    let session_pointer = (*client_pointer).session();
    let tty = &raw mut (*client_pointer).tty;
    let session = &*session_pointer;
    let current_winlink = &*session.current();
    let window_pointer = current_winlink.window();
    let mode = (*tty).mode;
    if (*client_pointer)
        .flags
        .intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED)
    {
        return;
    }
    if (*client_pointer)
        .flags
        .intersects(ClientFlags::ALL_REDRAW)
    {
        crate::log_debug!(
            "{}: redraw{}{}{}{}{}",
            LogBytes((*client_pointer).name()),
            if (*client_pointer)
                .flags
                .intersects(crate::app::server_client::ClientFlags::REDRAW_WINDOW)
            {
                " window"
            } else {
                ""
            },
            if (*client_pointer)
                .flags
                .intersects(crate::app::server_client::ClientFlags::REDRAW_STATUS)
            {
                " status"
            } else {
                ""
            },
            if (*client_pointer)
                .flags
                .intersects(crate::app::server_client::ClientFlags::REDRAW_BORDERS)
            {
                " borders"
            } else {
                ""
            },
            if (*client_pointer)
                .flags
                .intersects(crate::app::server_client::ClientFlags::REDRAW_OVERLAY)
            {
                " overlay"
            } else {
                ""
            },
            if (*client_pointer)
                .flags
                .intersects(crate::app::server_client::ClientFlags::REDRAW_MENU)
            {
                " menu"
            } else {
                ""
            },
        );
    }
    let redraw_needed = (*client_pointer)
        .flags
        .intersects(ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS)
        || server_client_any_pane_redraw(&*client_pointer);
    if !redraw_needed {
        (*client_pointer)
            .flags
            .remove(ClientFlags::STATUS_FORCE);
        return;
    }
    let pending_bytes = tty_output_len(tty);
    if pending_bytes != 0
        || (*tty)
            .flags
            .contains(TtyFlags::BLOCK)
    {
        if pending_bytes != 0 {
            crate::log_debug!("{}: redraw deferred ({pending_bytes} left)", LogBytes((*client_pointer).name()));
        } else {
            crate::log_debug!("{}: redraw deferred (blocked)", LogBytes((*client_pointer).name()));
        }
        let (core, _) = server_client_core(&*client_pointer);
        let owner = DeadlineOwner::Role;
        if !core.is_armed(owner, DeadlineKind::Redraw) {
            crate::log_debug!("redraw timer started");
            let order = core
                .role_deadline_order(DeadlineKind::Redraw)
                .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "out of memory"));
            core.try_arm(owner, DeadlineKind::Redraw, order, Instant::now() + Duration::from_millis(1))
                .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::last(), "out of memory"));
        }
        let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
        while !pane_pointer.is_null() {
            if (*pane_pointer)
                .flags
                .contains(PaneFlags::REDRAW)
            {
                (*client_pointer)
                    .flags
                    .insert(ClientFlags::REDRAW_WINDOW);
                break;
            }
            if (*pane_pointer)
                .flags
                .contains(PaneFlags::REDRAWSCROLLBAR)
            {
                (*client_pointer)
                    .flags
                    .insert(ClientFlags::REDRAW_SCROLLBARS);
            }
            pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
        }
        return;
    }
    crate::log_debug!("{}: redraw needed", LogBytes((*client_pointer).name()));
    let saved_flags = (*tty).flags & (TtyFlags::BLOCK | TtyFlags::FREEZE | TtyFlags::NO_CURSOR);
    (*tty).flags = (*tty).flags & !(TtyFlags::BLOCK | TtyFlags::FREEZE) | TtyFlags::NO_CURSOR;
    if !(*client_pointer)
        .flags
        .contains(ClientFlags::REDRAW_WINDOW)
    {
        let mut pane_pointer = crate::mux::window::window_pane_first(window_pointer);
        while !pane_pointer.is_null() {
            if (*pane_pointer)
                .flags
                .contains(PaneFlags::REDRAW)
            {
                crate::log_debug!(
                    "server_client_check_redraw: redraw pane %{}",
                    (*pane_pointer)
                        .id
                        .get()
                );
                redraw_pane(client_pointer, pane_pointer);
            } else if (*pane_pointer)
                .flags
                .contains(PaneFlags::REDRAWSCROLLBAR)
                || (*client_pointer)
                    .flags
                    .contains(ClientFlags::REDRAW_SCROLLBARS)
            {
                crate::log_debug!(
                    "server_client_check_redraw: redraw scrollbar %{}",
                    (*pane_pointer)
                        .id
                        .get()
                );
                redraw_pane_scrollbar(client_pointer, pane_pointer);
            }
            pane_pointer = crate::mux::window::window_pane_next(window_pointer, pane_pointer);
        }
    }
    if (*client_pointer)
        .flags
        .intersects(ClientFlags::ALL_REDRAW)
    {
        let client = &*client_pointer;
        let core = client
            .core_handle
            .expect("attached client has no core owner");
        let owner = OptionOwner::Session(
            client
                .session_key()
                .expect("attached client has no session key"),
        );
        if option_number(core.state(), owner, b"set-titles") != 0 {
            server_client_set_title(client_pointer);
            server_client_set_path(client_pointer);
        }
        server_client_set_progress_bar(client_pointer);
        redraw_screen(client_pointer);
    }
    (*tty).flags = (*tty).flags & !TtyFlags::NO_CURSOR | saved_flags & TtyFlags::NO_CURSOR;
    tty_update_mode(tty, mode, ptr::null_mut());
    (*tty).flags = (*tty).flags & !(TtyFlags::BLOCK | TtyFlags::FREEZE | TtyFlags::NO_CURSOR) | saved_flags;
    (*client_pointer)
        .flags
        .remove(ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE);
    (*client_pointer).redraw = tty_output_len(tty);
    crate::log_debug!("{}: redraw added {} bytes", LogBytes((*client_pointer).name()), (*client_pointer).redraw);
}

struct InvalidClientMessage;

type ClientMessageResult = Result<(), InvalidClientMessage>;

pub(crate) unsafe fn server_client_dispatch(
    client_pointer: *mut Client,
    message: Option<&mut PeerMessage>,
    driver: &mut crate::app::driver::RoleDriver,
) {
    if (*client_pointer)
        .flags
        .contains(ClientFlags::DEAD)
    {
        return;
    }
    let Some(message) = message else {
        server_client_lost(client_pointer);
        return;
    };
    let (core, key) = server_client_core(&*client_pointer);
    let file_scope = FileScope::Client(key);
    let header = message.header();
    let payload_is_empty = message
        .payload()
        .is_empty();
    let message_type = MessageType(header.message_type);
    let result = match message_type {
        MessageType::MSG_IDENTIFY_CLIENTPID
        | MessageType::MSG_IDENTIFY_CWD
        | MessageType::MSG_IDENTIFY_ENVIRON
        | MessageType::MSG_IDENTIFY_FEATURES
        | MessageType::MSG_IDENTIFY_FLAGS
        | MessageType::MSG_IDENTIFY_LONGFLAGS
        | MessageType::MSG_IDENTIFY_STDIN
        | MessageType::MSG_IDENTIFY_STDOUT
        | MessageType::MSG_IDENTIFY_TERM
        | MessageType::MSG_IDENTIFY_TERMINFO
        | MessageType::MSG_IDENTIFY_TTYNAME
        | MessageType::MSG_IDENTIFY_DONE => server_client_dispatch_identify(client_pointer, message, driver),
        MessageType::MSG_COMMAND => server_client_dispatch_command(client_pointer, message),
        MessageType::MSG_RESIZE => {
            if !payload_is_empty {
                Err(InvalidClientMessage)
            } else if (*client_pointer)
                .flags
                .contains(ClientFlags::CONTROL)
            {
                Ok(())
            } else {
                server_client_update_latest(&mut *client_pointer);
                let old_width = (*client_pointer)
                    .tty
                    .width;
                let old_height = (*client_pointer)
                    .tty
                    .height;
                tty_resize(&raw mut (*client_pointer).tty);
                tty_repeat_requests(&raw mut (*client_pointer).tty, 0);
                recalculate_sizes();
                if let Some(overlay_pointer) = (&mut *client_pointer).overlay_pointer() {
                    PopupState::resize(client_pointer, overlay_pointer);
                }
                server_redraw_client(client_pointer);
                if !(*client_pointer)
                    .session()
                    .is_null()
                {
                    server_client_fire_resized(client_pointer, old_width, old_height);
                }
                Ok(())
            }
        }
        MessageType::MSG_EXITING => {
            if !payload_is_empty {
                Err(InvalidClientMessage)
            } else {
                server_client_set_session(client_pointer, ptr::null_mut());
                recalculate_sizes();
                if (*client_pointer)
                    .flags
                    .contains(ClientFlags::TERMINAL)
                {
                    tty_close(&raw mut (*client_pointer).tty);
                } else {
                    let _ = (*client_pointer).send(&mut *server_proc(), MessageType::MSG_EXITED, &[]);
                }
                Ok(())
            }
        }
        MessageType::MSG_WAKEUP | MessageType::MSG_UNLOCK => {
            if !payload_is_empty {
                Err(InvalidClientMessage)
            } else if !(*client_pointer)
                .flags
                .contains(ClientFlags::SUSPENDED)
            {
                Ok(())
            } else {
                (*client_pointer)
                    .flags
                    .remove(ClientFlags::SUSPENDED);
                if (*client_pointer).fd != -1
                    && !(*client_pointer)
                        .session()
                        .is_null()
                {
                    let session_pointer = (*client_pointer).session();
                    if gettimeofday(&raw mut (*client_pointer).activity_time, NULL) != 0 {
                        crate::fatal!(nix::errno::Errno::last(), "gettimeofday failed");
                    }
                    tty_start_tty(&raw mut (*client_pointer).tty);
                    server_redraw_client(client_pointer);
                    recalculate_sizes();
                    session_update_activity(session_pointer, &raw mut (*client_pointer).activity_time);
                }
                Ok(())
            }
        }
        MessageType::MSG_SHELL => {
            if !payload_is_empty {
                Err(InvalidClientMessage)
            } else {
                server_client_dispatch_shell(&mut *client_pointer);
                Ok(())
            }
        }
        MessageType::MSG_WRITE_READY => {
            if file_write_ready(core, file_scope, message).is_ok() {
                Ok(())
            } else {
                Err(InvalidClientMessage)
            }
        }
        MessageType::MSG_WRITE_DONE => {
            if file_write_done(core, file_scope, message).is_ok() {
                Ok(())
            } else {
                Err(InvalidClientMessage)
            }
        }
        MessageType::MSG_READ => {
            if file_read_data(core, file_scope, message).is_ok() {
                Ok(())
            } else {
                Err(InvalidClientMessage)
            }
        }
        MessageType::MSG_READ_DONE => {
            if file_read_done(core, file_scope, message).is_ok() {
                Ok(())
            } else {
                Err(InvalidClientMessage)
            }
        }
        _ => Ok(()),
    };
    if result.is_ok() {
        return;
    }
    crate::log_debug!("client {client_pointer:p} invalid message type {}", header.message_type);
    let peer_id = (*client_pointer)
        .peer
        .expect("live client is missing its peer");
    proc_kill_peer(&mut *server_proc(), peer_id);
}
unsafe fn server_client_read_only(item: QueueItemId, io: &mut crate::app::driver::IoContext<'_>) -> CmdResult {
    io.core()
        .queue_item(item)
        .error_fmt(|message| message.bytes(b"client is read-only"));
    Err(CmdError)
}
unsafe fn server_client_default_command(
    item: QueueItemId,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let client_pointer = io
        .core()
        .queue_item(item)
        .client();
    let cmdlist = option_command(io.core(), OptionOwner::Global, b"default-client-command")
        .expect("default-client-command is set");
    let new_item = if (*client_pointer)
        .flags
        .intersects(ClientFlags::READ_ONLY)
        && !cmdlist.all_have(CmdEntryFlags::READ_ONLY)
    {
        cmdq_get_callback(b"server_client_read_only\0".as_ptr() as *const ::core::ffi::c_char, |item, io| {
            server_client_read_only(item, io)
        })
    } else {
        cmdq_get_command(cmdlist, None)
    };
    io.core()
        .insert_after(item, new_item);
    Ok(CmdFlow::Normal)
}
unsafe fn server_client_command_done(
    item: QueueItemId,
    io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let client_pointer = io
        .core()
        .queue_item(item)
        .client();
    if !(*client_pointer)
        .flags
        .contains(ClientFlags::ATTACHED)
    {
        (*client_pointer)
            .flags
            .insert(ClientFlags::EXIT);
    } else if !(*client_pointer)
        .flags
        .contains(ClientFlags::EXIT)
    {
        if (*client_pointer)
            .flags
            .contains(ClientFlags::CONTROL)
        {
            let client = (*client_pointer)
                .model_key
                .expect("control client is not registered");
            io.core()
                .control(client)
                .ready();
        }
        tty_send_requests(&raw mut (*client_pointer).tty);
    }
    Ok(CmdFlow::Normal)
}
unsafe fn server_client_dispatch_command(
    client_pointer: *mut Client,
    message: &mut PeerMessage,
) -> ClientMessageResult {
    let mut argc = 0;
    let mut argv: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    if (*client_pointer)
        .flags
        .contains(ClientFlags::EXIT)
    {
        return Ok(());
    }
    let payload = message.payload_mut();
    if payload.len() < size_of::<CommandMessageHeader>() {
        return Err(InvalidClientMessage);
    }
    let data = payload
        .as_ptr()
        .cast::<CommandMessageHeader>()
        .read_unaligned();
    let packed_arguments = &mut payload[size_of::<CommandMessageHeader>()..];
    if !packed_arguments.is_empty() && packed_arguments.last() != Some(&0) {
        return Err(InvalidClientMessage);
    }
    '_error: {
        if cmd_unpack_argv(
            packed_arguments
                .as_mut_ptr()
                .cast(),
            packed_arguments.len(),
            data.argc,
            &raw mut argv,
        ) != 0
        {
            cause = xstrdup(b"command too long\0".as_ptr() as *const ::core::ffi::c_char);
        } else {
            argc = data.argc;
            let new_item = if argc == 0 {
                cmdq_get_callback(
                    b"server_client_default_command\0".as_ptr() as *const ::core::ffi::c_char,
                    |item, io| server_client_default_command(item, io),
                )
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
                        if (*client_pointer)
                            .flags
                            .contains(ClientFlags::READ_ONLY)
                            && !list.all_have(CmdEntryFlags::READ_ONLY)
                        {
                            cmdq_get_callback(
                                b"server_client_read_only\0".as_ptr() as *const ::core::ffi::c_char,
                                |item, io| server_client_read_only(item, io),
                            )
                        } else {
                            cmdq_get_command(list, None)
                        }
                    }
                }
            };
            let core = crate::app::core::current_core().state();
            core.append(client_pointer, new_item);
            let done = cmdq_get_callback(
                b"server_client_command_done\0".as_ptr() as *const ::core::ffi::c_char,
                |item, io| server_client_command_done(item, io),
            );
            core.append(client_pointer, done);
            return Ok(());
        }
    }
    cmd_free_argv(argc, argv);
    let core = crate::app::core::current_core().state();
    core.append(client_pointer, cmdq_get_error(cause));
    free(cause.cast());
    (*client_pointer)
        .flags
        .insert(ClientFlags::EXIT);
    Ok(())
}
unsafe fn server_client_dispatch_identify(
    client_pointer: *mut Client,
    message: &mut PeerMessage,
    driver: &mut crate::app::driver::RoleDriver,
) -> ClientMessageResult {
    if (*client_pointer)
        .flags
        .contains(ClientFlags::IDENTIFIED)
    {
        return Err(InvalidClientMessage);
    }
    let header = message.header();
    let message_type = MessageType(header.message_type);
    match message_type {
        MessageType::MSG_IDENTIFY_FEATURES => {
            let Some(feature_bits) = server_client_identified_i32(message) else {
                return Err(InvalidClientMessage);
            };
            let features = TerminalFeatures::from_bits_retain(feature_bits);
            (*client_pointer)
                .term_features
                .insert(features);
            let feature_names = tty_get_features(features);
            crate::log_debug!(
                "client {client_pointer:p} IDENTIFY_FEATURES {}",
                LogBytes(feature_names.as_bytes())
            );
        }
        MessageType::MSG_IDENTIFY_FLAGS => {
            let Some(flags) = server_client_identified_i32(message) else {
                return Err(InvalidClientMessage);
            };
            (*client_pointer)
                .flags
                .insert(ClientFlags::from_bits_retain(flags as u64));
            crate::log_debug!("client {client_pointer:p} IDENTIFY_FLAGS {flags:#x}");
        }
        MessageType::MSG_IDENTIFY_LONGFLAGS => {
            let Some(long_flags) = server_client_identified_u64(message) else {
                return Err(InvalidClientMessage);
            };
            (*client_pointer)
                .flags
                .insert(ClientFlags::from_bits_retain(long_flags));
            crate::log_debug!("client {client_pointer:p} IDENTIFY_LONGFLAGS {long_flags:#x}");
        }
        MessageType::MSG_IDENTIFY_TERM => {
            let Some(term_name) = server_client_identified_string(message) else {
                return Err(InvalidClientMessage);
            };
            crate::log_debug!("client {client_pointer:p} IDENTIFY_TERM {}", LogBytes(&term_name));
            (*client_pointer).term_name = Some(term_name);
        }
        MessageType::MSG_IDENTIFY_TERMINFO => {
            let Some(term_capability) = server_client_identified_string(message) else {
                return Err(InvalidClientMessage);
            };
            crate::log_debug!("client {client_pointer:p} IDENTIFY_TERMINFO {}", LogBytes(&term_capability));
            (*client_pointer)
                .term_caps
                .push(term_capability);
        }
        MessageType::MSG_IDENTIFY_TTYNAME => {
            let Some(tty_name) = server_client_identified_string(message) else {
                return Err(InvalidClientMessage);
            };
            crate::log_debug!("client {client_pointer:p} IDENTIFY_TTYNAME {}", LogBytes(&tty_name));
            (*client_pointer).ttyname = Some(tty_name);
        }
        MessageType::MSG_IDENTIFY_CWD => {
            let Some(cwd) = server_client_identified_string(message) else {
                return Err(InvalidClientMessage);
            };
            crate::log_debug!("client {client_pointer:p} IDENTIFY_CWD {}", LogBytes(&cwd));
            let path = build_c_string_or_fatal(|writer| writer.bytes(&cwd));
            if access(path.as_ptr(), X_OK) == 0 {
                (*client_pointer).cwd = Some(cwd);
            } else {
                let home = match find_home() {
                    Some(home) => home,
                    None => b"/"
                        .as_slice()
                        .into(),
                };
                (*client_pointer).cwd = Some(home);
            }
        }
        MessageType::MSG_IDENTIFY_STDIN => {
            if !message
                .payload()
                .is_empty()
            {
                return Err(InvalidClientMessage);
            }
            let fd = server_client_receive_descriptor(&mut client_identified(client_pointer).stdin, message);
            crate::log_debug!("client {client_pointer:p} IDENTIFY_STDIN {fd}");
        }
        MessageType::MSG_IDENTIFY_STDOUT => {
            if !message
                .payload()
                .is_empty()
            {
                return Err(InvalidClientMessage);
            }
            let fd = server_client_receive_descriptor(&mut client_identified(client_pointer).stdout, message);
            crate::log_debug!("client {client_pointer:p} IDENTIFY_STDOUT {fd}");
        }
        MessageType::MSG_IDENTIFY_ENVIRON => {
            let Some(environment_entry) = server_client_identified_string(message) else {
                return Err(InvalidClientMessage);
            };
            if environment_entry.contains(&b'=') {
                (*client_pointer)
                    .environ
                    .put(&environment_entry, false);
            }
            crate::log_debug!("client {client_pointer:p} IDENTIFY_ENVIRON {}", LogBytes(&environment_entry));
        }
        MessageType::MSG_IDENTIFY_CLIENTPID => {
            let Some(raw_pid) = server_client_identified_i32(message) else {
                return Err(InvalidClientMessage);
            };
            (*client_pointer).pid = Pid::from_raw(raw_pid);
            crate::log_debug!("client {client_pointer:p} IDENTIFY_CLIENTPID {}", (*client_pointer).pid);
        }
        _ => {}
    }
    if message_type != MessageType::MSG_IDENTIFY_DONE {
        return Ok(());
    }
    (*client_pointer)
        .flags
        .insert(ClientFlags::IDENTIFIED);
    if (*client_pointer)
        .term_name
        .as_ref()
        .is_none_or(|name| name.is_empty())
    {
        (*client_pointer).term_name = Some(BString::from(b"unknown"));
    }
    if !(*client_pointer)
        .tty_name()
        .is_empty()
    {
        (*client_pointer).name = (*client_pointer)
            .ttyname
            .clone();
    } else {
        (*client_pointer).name = Some(
            format!("client-{}", (*client_pointer).pid)
                .into_bytes()
                .into(),
        );
    }
    crate::log_debug!("client {client_pointer:p} name is {}", LogBytes((*client_pointer).name()));
    if (*client_pointer)
        .flags
        .contains(ClientFlags::CONTROL)
    {
        let (core, client) = server_client_core(&*client_pointer);
        core.state()
            .control(client)
            .start();
    } else if let Some(stdin) = client_identified(client_pointer)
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
                    return Err(InvalidClientMessage);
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
        (*client_pointer).fd = raw_fd;
        let client = &mut *client_pointer;
        let native_tty = &mut *client
            .tty
            .native;
        native_tty.resource = Some(resource);
        native_tty.source = Some(source);
        native_tty.progress = Some(progress);
        native_tty.lifecycle = crate::terminal::tty::TtyNativeLifecycle::Idle;
        if (*client_pointer)
            .tty
            .initialize_from_fd(BorrowedFd::borrow_raw(raw_fd))
            != 0
        {
            let mut io = driver.io_context();
            let _ = io
                .resources_mut()
                .begin_quiesce(resource, crate::runtime::io::QuiesceIntent::Close);
            let _ = io
                .resources_mut()
                .finish_quiesce(resource);
            (*client_pointer).fd = -1;
        } else {
            tty_resize(&raw mut (*client_pointer).tty);
            (*client_pointer)
                .flags
                .insert(ClientFlags::TERMINAL);
        }
        // A terminal client writes through its TTY, so stdout is closed here
        // exactly as upstream closes it.
        client_identified(client_pointer).stdout = None;
    }
    if (*client_pointer)
        .flags
        .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
    {
        events_fire(Notification::ClientCreated(NotificationData::for_client(&mut *client_pointer)));
    }
    if (*client_pointer)
        .flags
        .intersects(ClientFlags::BRACKET_PASTING | ClientFlags::ASSUME_PASTING)
        && current_time() - (*client_pointer).paste_time > PASTE_TIME_LIMIT_SECONDS
    {
        crate::log_debug!("{}: paste time limit exceeded", LogBytes((*client_pointer).name()));
        (*client_pointer)
            .flags
            .remove(ClientFlags::BRACKET_PASTING | ClientFlags::ASSUME_PASTING);
    }
    if !(*client_pointer)
        .flags
        .contains(ClientFlags::EXIT)
        && !(*client_pointer)
            .core_handle
            .expect("client missing core handle")
            .state()
            .with_config_state(ConfigState::is_finished)
        && client_pointer == server_clients!(first)
    {
        start_cfg();
    }
    Ok(())
}
unsafe fn server_client_dispatch_shell(client: &mut Client) {
    let core = client
        .core_handle
        .expect("client missing core handle");
    let mut shell = option_string(core.state(), OptionOwner::GlobalSession, b"default-shell");
    if !checkshell(&shell) {
        shell = c_bytes!(_PATH_BSHELL.as_ptr()).into();
    }
    let shell = build_c_string_or_fatal(|writer| writer.bytes(&shell));
    let _ = client.send(&mut *server_proc(), MessageType::MSG_SHELL, shell.as_bytes_with_nul());
    let peer_id = client
        .peer
        .expect("live client is missing its peer");
    proc_kill_peer(&mut *server_proc(), peer_id);
}
pub unsafe fn server_client_remove_pane(pane_pointer: *mut Pane) {
    let pane_id = (*pane_pointer)
        .id
        .get() as i32;
    for client_pointer in server_clients!(snapshot) {
        let client = &mut *client_pointer;
        if client
            .tty
            .mouse_last_pane
            == pane_id
        {
            client
                .tty
                .mouse_last_pane = -1;
            client
                .tty
                .mouse_drag_update = None;
            client
                .tty
                .mouse_scrolling = false;
        }
    }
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

    unsafe fn visit_active_clients(mut callback: impl FnMut(*mut Client)) {
        for client_pointer in server_clients!(snapshot) {
            callback(client_pointer);
        }
    }

    unsafe fn register_test_client(model: CoreHandle, name: &[u8]) -> ClientKey {
        let mut owner = Box::new(Client::empty());
        owner.name = Some(BString::from(name));
        owner.core_handle = Some(model);
        let client_pointer = owner.as_mut() as *mut Client;
        let key = model
            .with_registry(|registry| registry.try_insert_client(owner))
            .unwrap_or_else(|_| panic!("test client registry is full"));
        (*client_pointer).model_key = Some(key);
        key
    }

    unsafe fn remove_test_client(model: CoreHandle, key: ClientKey) {
        let owner = model.with_registry(|registry| {
            assert!(registry.detach_client(key));
            assert_eq!(registry.unpin_client(key), Ok(0));
            registry
                .remove_client(key)
                .expect("detached test client was not removed")
        });
        drop(owner);
    }

    #[test]
    fn client_iteration_rechecks_removal_and_keeps_acceptance_order() {
        let core = crate::app::core::test_core();
        let model = core.handle();
        let first = unsafe { register_test_client(model, b"first") };
        let removed = unsafe { register_test_client(model, b"removed") };
        let third = unsafe { register_test_client(model, b"third") };
        let fourth = unsafe { register_test_client(model, b"fourth") };
        let mut events = Vec::new();

        unsafe {
            visit_active_clients(|client_pointer| {
                let name = (*client_pointer)
                    .name()
                    .to_vec();
                events.push(name.clone());
                if name == b"first" {
                    remove_test_client(model, removed);
                    events.push(b"removed-second".to_vec());
                }
            });
        }

        assert_eq!(
            events,
            [b"first".to_vec(), b"removed-second".to_vec(), b"third".to_vec(), b"fourth".to_vec(),],
        );
        assert!(unsafe {
            model.with_registry(|registry| {
                registry
                    .client(removed)
                    .is_none()
            })
        });

        for key in [first, third, fourth] {
            unsafe { remove_test_client(model, key) };
        }
    }

    #[test]
    fn opening_a_non_terminal_returns_raw_error_bytes() {
        let mut client = Client::empty();

        let error = unsafe { server_client_open(&raw mut client) }.expect_err("non-terminal client opened");

        assert_eq!(error, b"not a terminal");
    }

    /// A client allocated the way the server allocates one, minus everything
    /// identification does not touch.
    struct IdentifyingClient {
        storage: Box<MaybeUninit<Client>>,
    }

    impl IdentifyingClient {
        fn new() -> Self {
            let mut storage = Box::<MaybeUninit<Client>>::new(MaybeUninit::new(Client::empty()));
            unsafe {
                let pointer = storage.as_mut_ptr();
                ptr::addr_of_mut!((*pointer).tty).write(crate::terminal::tty::Tty::new());
                ptr::addr_of_mut!((*pointer).identified).write(IdentifiedDescriptors::default());
                (*pointer).fd = -1;
            }
            Self {
                storage,
            }
        }

        fn pointer(&mut self) -> *mut Client {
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
                message_type: MessageType::MSG_IDENTIFY_STDIN.0,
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
    #[cfg(soma_internal_resource_probe)]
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
    #[cfg(soma_internal_resource_probe)]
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
    #[cfg(soma_internal_resource_probe)]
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
