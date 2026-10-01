use crate::app::core::{CoreHandle, CoreState, DeferredFree};
use crate::app::file::{
    file_fire_done, file_keys, file_pending_bytes, file_read_data, file_read_done, file_write_done,
    file_write_ready,
};
use crate::command::cmd_find::FindFlags;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_queue::QueueItemBatch;
use crate::command::cmd_queue::QueueItemId;
use crate::command::cmd_queue::cmdq_get_command;
use crate::config::key_bindings::key_bindings_dispatch;
use crate::config::options::{
    OptionOwner, command as option_command, number as option_number, string as option_string,
};
use crate::environment::Environment;
use crate::format::{FormatTree, format_lost_client};
use crate::ipc::messages::{CommandMessage, CommandMessageDecodeError, InvalidClientMessage};
use crate::ipc::owned::PeerMessage;
use crate::mux::model::{ClientKey, FileScope, ModelRegistry, SessionKey, WindowKey};
pub use crate::mux::session::Session;
pub use crate::mux::window::{Pane, PaneBorderLines, VisibleRange, VisibleRanges, Window};
use crate::mux::window::{
    PaneFlags, window_pane_contains, window_pane_get_pane_status, window_pane_has_prompt, window_pane_key,
    window_pane_paste, window_pane_scrollbar_show, window_pane_scrollbar_start_timer, window_pane_send_resize,
    window_pane_send_theme_update, window_pane_set_mode, window_pane_status_get_range,
    window_redraw_active_switch, window_set_active_pane, window_update_focus,
};
use crate::mux::{PaneId, SessionId};
pub use crate::process::proc::MessageType;
use crate::process::proc::{
    PeerDispatch, PeerId, Process, proc_add_peer_connection, proc_kill_peer, proc_remove_peer,
};
use crate::runtime::buffer::Buffer;
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use crate::runtime::io::{ModelLink, UnregisteredResource};
use crate::runtime::witness::Descriptor;
use crate::terminal::screen::ScreenMode;
pub use crate::terminal::screen::{ProgressBar, Screen};
use crate::terminal::style::RangeType;
pub use crate::terminal::tty::Tty;
use crate::terminal::tty::{TtyClient, TtyDriver, TtyFlags, TtyViewport};
use crate::terminal::tty::{TtyOutputCommand, TtyOutputContext, TtyOutputOptions};
use crate::terminal::tty_driver::{TtyDriverEvent, TtyTerminalCause};
use crate::terminal::tty_keys::MouseEvent;
pub use crate::ui::prompt::PromptKeyResult;
pub use crate::ui::status::StatusLine;
use crate::ui::status::{
    status_free, status_get_range, status_handle_deadline, status_init, status_message_clear,
    status_prompt_cursor, status_timer_start,
};
use bstr::BString;
use nix::unistd::Pid;
use std::collections::VecDeque;
use std::os::fd::{AsRawFd, OwnedFd};
use std::ptr;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

use crate::command::cmd::{ArgValue, CmdEntryFlags, CmdError, CmdFlow, CmdResult};
use crate::command::cmd_parse::cmd_parse_from_arguments;
pub use crate::config::key_bindings::{KeyBinding, KeyTable, KeyTableRef};
pub use crate::control::ControlState;
use crate::terminal::input::{InputRequestId, input_cancel_requests, input_handle_deadline};
pub use crate::terminal::tty::TtyCode;
pub use crate::ui::prompt::Prompt;
pub use crate::ui::screen_redraw::RedrawScene;

use crate::events::{Events, Notification, NotificationData};
use crate::mux::alerts::alerts_check_session;
use crate::mux::names::check_window_name;
use crate::mux::resize::WindowResizes;

use crate::mux::window::PanePrompts;
use crate::mux::window_visible::window_visible_ranges;
use crate::ui::menu::{menu_close, menu_key};
use crate::ui::popup::PopupState;
use crate::ui::screen_redraw::{redraw_pane, redraw_pane_scrollbar, redraw_screen};
use crate::ui::window_copy::window_copy_add;

use crate::app::log::{LogBytes, log_get_level};
use crate::app::server::active_client_keys;
use crate::app::tmux::{checkshell, find_home_for_core};
use crate::command::cmd_queue::cmdq_get_error;
use crate::config::cfg::{ConfigState, start_cfg};
use crate::mux::resize::recalculate_sizes;
use crate::mux::window_visible::window_position_is_visible;
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::libc_bindings::gettimeofday;
pub use crate::platform::libc_bindings::timeval;
use crate::terminal::colour::{Colour, ThemeColour};
use crate::terminal::tty_features::{TerminalFeatures, tty_get_features};
use crate::terminal::utf8::strvis_bytes;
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
    identified: IdentifiedDescriptors,
    pub retval: i32,
    pub creation_time: timeval,
    pub activity_time: timeval,
    last_activity_time: timeval,
    pub environ: Environment,
    title: Option<BString>,
    path: Option<BString>,
    pub cwd: Option<BString>,
    progress_bar: ProgressBar,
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
    repeat_deadline_order: Option<DeadlineDispatchOrder>,
    click_deadline_order: Option<DeadlineDispatchOrder>,
    click_location: Option<MouseLocation>,
    click_pane: Option<PaneId>,
    exit_deadline_order: Option<DeadlineDispatchOrder>,
    click_button: u32,
    click_event: MouseEvent,
    pub status: StatusLine,
    pub(crate) status_deadline_order: Option<DeadlineDispatchOrder>,
    pub(crate) format_cycle_deadline_order: Option<DeadlineDispatchOrder>,
    pub theme: ClientTheme,
    /// Parser-owned requests awaiting replies from this client's terminal.
    pub(crate) input_requests: VecDeque<InputRequestId>,
    pub flags: ClientFlags,
    pub exit_type: ClientExitType,
    exit_msgtype: MessageType,
    exit_session: BString,
    pub exit_message: Option<BString>,
    keys: ClientKeys,
    paste: ClientPaste,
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
    overlay_deadline_order: Option<DeadlineDispatchOrder>,
    pub source_file_depth: usize,
    clipboard_panes: Vec<u32>,
    pub(crate) core_handle: Option<CoreHandle>,
    pub(crate) model_key: Option<ClientKey>,
    teardown_started: bool,
}

impl Client {
    /// Requests the full client refresh used by attach, overlay and terminal changes.
    pub(crate) fn request_redraw(&mut self) {
        self.flags
            .insert(ClientFlags::ALL_REDRAW);
    }

    /// Requests a status refresh without forcing the window to redraw.
    pub(crate) fn request_status_redraw(&mut self) {
        self.flags
            .insert(ClientFlags::REDRAW_STATUS);
    }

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
            status: StatusLine::default(),
            status_deadline_order: None,
            format_cycle_deadline_order: None,
            theme: ClientTheme::THEME_UNKNOWN,
            input_requests: VecDeque::new(),
            flags: ClientFlags::empty(),
            exit_type: ClientExitType::default(),
            exit_msgtype: MessageType(0),
            exit_session: BString::default(),
            exit_message: None,
            keys: ClientKeys::default(),
            paste: ClientPaste::default(),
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

    pub(crate) fn identified(&mut self) -> &mut IdentifiedDescriptors {
        &mut self.identified
    }

    /// Clones the client's counted key-table reference for use across callbacks.
    pub fn key_table_ref(&self) -> Option<KeyTableRef> {
        self.keys
            .table_ref()
    }

    /// Replaces the client's counted key-table reference.
    pub fn set_key_table(&mut self, key_table: KeyTableRef) {
        self.keys
            .set_table(key_table);
    }

    pub(crate) fn use_key_table(&mut self, core: &CoreState, name: Option<&[u8]>) {
        let name = match name {
            Some(name) => BString::from(name),
            None => default_key_table(core, self.session_key()),
        };
        self.keys
            .set_table(ClientKeys::activate_table(core, &name));
    }

    fn key_table_activity_diff(&self) -> u64 {
        self.keys
            .activity_diff(self.activity_time)
    }

    fn is_default_key_table(&self, core: &CoreState, table: &KeyTable) -> bool {
        table.name() == default_key_table(core, self.session_key()).as_slice()
    }

    fn is_bracket_paste(&mut self, core: &CoreState, key: Key) -> bool {
        let name = self
            .name
            .as_ref()
            .map_or(b"".as_slice(), |name| name.as_slice());
        self.paste
            .is_bracket_paste(core, &mut self.flags, key, name)
    }

    fn is_assume_paste(&mut self, core: &CoreState) -> bool {
        if self
            .flags
            .intersects(ClientFlags::BRACKET_PASTING)
        {
            return false;
        }
        let owner = OptionOwner::Session(
            self.session_key()
                .expect("attached client has no session key"),
        );
        let threshold = option_number(core, owner, b"assume-paste-time");
        if threshold == 0 {
            return false;
        }
        let has_bracket_paste = self
            .tty
            .term()
            .has(TtyCode::TTYC_ENBP);
        let name = self
            .name
            .as_ref()
            .map_or(b"".as_slice(), |name| name.as_slice());
        self.paste
            .is_assume_paste(
                core,
                &mut self.flags,
                (self.activity_time, self.last_activity_time),
                threshold,
                has_bracket_paste,
                name,
            )
    }

    fn repeat_time(&self, core: &CoreState, binding: &KeyBinding) -> u32 {
        if !binding.repeat() {
            return 0;
        }
        let owner = OptionOwner::Session(
            self.session_key()
                .expect("attached client has no session key"),
        );
        let mut repeat = option_number(core, owner, b"repeat-time") as u32;
        if repeat == 0 {
            return 0;
        }
        if !self
            .flags
            .intersects(ClientFlags::REPEAT)
            || binding.key()
                != self
                    .keys
                    .last_key()
        {
            let initial = option_number(core, owner, b"initial-repeat-time") as u32;
            if initial != 0 {
                repeat = initial;
            }
        }
        repeat
    }

    fn start_exit_timer(&self, core: &CoreState) {
        let key = self
            .model_key
            .expect("client missing model key");
        let owner = DeadlineOwner::Client(key);
        if core.is_armed(owner, DeadlineKind::ClientExit) {
            return;
        }
        core.try_arm(
            owner,
            DeadlineKind::ClientExit,
            self.exit_deadline_order
                .expect("client missing exit deadline order"),
            Instant::now() + Duration::from_secs(10),
        )
        .unwrap_or_else(|_| crate::fatalx!("client exit deadline registration failed"));
    }

    fn update_latest(core: &CoreState, key: ClientKey) {
        let window = core.with_registry_mut(|registry| {
            let window = registry
                .client_current_window(key)?
                .key
                .expect("current window key");
            let owner = registry
                .window_mut(window)
                .expect("current window is live");
            if owner.latest == Some(key) {
                return None;
            }
            owner.latest = Some(key);
            Some(window)
        });
        let Some(window) = window else { return };
        let owner = OptionOwner::Window(window);
        if option_number(core, owner, b"window-size") == WINDOW_SIZE_LATEST as i64 {
            WindowResizes::new(core).recalculate(window, false);
        }
        Events::new(core).fire(Notification::ClientActive(NotificationData::for_client(core, key)));
    }

    /// Releases the client's counted key-table reference at client teardown.
    pub fn clear_key_table(&mut self) {
        self.keys
            .clear_table();
    }

    #[allow(unsafe_code)]
    fn resolve_model<T>(&self, resolve: impl FnOnce(&mut ModelRegistry) -> *mut T) -> *mut T {
        let core = self
            .core_handle
            .expect("client with a model key must have a core handle");
        // SAFETY: a registered client's handle names the live role core; the lookup does not re-enter
        // the registry or retain a reference past the closure.
        unsafe {
            core.state()
                .with_registry_mut(resolve)
        }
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

    /// Commits attachment history before focus, sizing and notification effects.
    fn commit_attachment(&mut self, previous: Option<SessionKey>, session: Option<SessionKey>) {
        if session.is_some() && previous.is_some() && previous != session {
            self.last_session = previous;
        } else if session.is_none() {
            self.last_session = None;
        }
        self.session = session;
        self.flags
            .insert(ClientFlags::FOCUSED);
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
    /// Returns the stored previous-session key without checking whether it still resolves.
    pub(crate) fn last_session_key(&self) -> Option<SessionKey> {
        self.last_session
    }

    /// Records attachment history without resolving a session during the client borrow.
    pub(crate) fn set_last_session_key(&mut self, session: Option<SessionKey>) {
        self.last_session = session;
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

    pub(crate) fn set_pan_window_key(&mut self, window: Option<WindowKey>) {
        self.pan_window = window;
    }

    /// Records the window whose pan offset should remain fixed.
    pub fn set_pan_window(&mut self, window: Option<&Window>) {
        self.set_pan_window_key(window.map(|window| {
            window
                .key
                .expect("client pan window must be registered")
        }));
    }
}

/// Executes a closed, non-reentrant output operation with no registry guard held.
pub(crate) fn dispatch_client_tty_output(
    core: &CoreState,
    key: ClientKey,
    command: TtyOutputCommand<'_>,
) -> i32 {
    let has_italics = matches!(&command,
        TtyOutputCommand::Attributes(cell, _) | TtyOutputCommand::Cell(cell, _)
            if cell.attributes.contains(crate::terminal::grid::CellAttributes::ITALICS))
        || matches!(&command, TtyOutputCommand::Command(..) | TtyOutputCommand::DrawLine { .. });
    let has_italics = has_italics
        && core.with_registry(|registry| {
            registry
                .client(key)
                .expect("TTY client is not registered")
                .tty
                .term()
                .has(TtyCode::TTYC_SITM)
        });
    let options = TtyOutputOptions::resolve(core, has_italics);
    let (result, effects) = core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(key)
            .expect("TTY client is not registered");
        let name = client
            .name
            .as_ref()
            .map_or(b"".as_slice(), |name| name.as_slice());
        let mut out = TtyOutputContext::new(
            name,
            client.flags,
            client.theme,
            &client.theme_colours,
            (&mut client.written, &mut client.discarded),
            options,
            core.tty_log(),
        );
        let has_overlay = client
            .overlay
            .is_some();
        let clip = match client
            .overlay
            .as_deref_mut()
        {
            Some(overlay) if overlay.checks_content() => {
                let (area, ranges) = overlay.output_clip();
                Some(crate::terminal::tty::OverlayClip::new(area, ranges))
            }
            _ => None,
        };
        out.set_overlay(has_overlay, clip);
        let result = client
            .tty
            .execute_output(&mut out, command);
        (result, out.effects())
    });
    core.with_registry_mut(|registry| {
        let client = registry
            .client_mut(key)
            .expect("TTY client is not registered");
        if effects.redraw {
            client.request_redraw();
        }
        client
            .tty
            .apply_output_effects(core, effects);
    });
    if effects.target_redraw {
        let TtyOutputCommand::Command(_, context) = command else {
            unreachable!("only drawing commands request target redraw");
        };
        context
            .redraw
            .expect("tty command without redraw callback")(core, context);
    }
    result
}

impl Client {
    pub(crate) fn can_print_file(&self) -> bool {
        !self
            .flags
            .intersects(ClientFlags::ATTACHED | ClientFlags::DEAD | ClientFlags::CONTROL)
    }

    fn set_path(core: &CoreState, key: ClientKey) {
        let path = core.with_registry_mut(|registry| {
            let window = registry.client_current_window(key)?;
            let pane = registry.pane(window.active_key()?)?;
            let path = pane
                .base()
                .path
                .as_deref()
                .map_or(b"".as_slice(), |path| path.as_slice());
            let client = registry
                .client(key)
                .expect("path client disappeared");
            if client
                .path
                .as_ref()
                .map(|cached| cached.as_slice())
                == Some(path)
            {
                return None;
            }
            let path = BString::from(path);
            let client = registry
                .client_mut(key)
                .expect("path client disappeared");
            let path = client
                .path
                .insert(path);
            Some(build_c_string_or_fatal(|value| value.bytes(path)))
        });
        if let Some(path) = path {
            dispatch_client_tty_output(core, key, TtyOutputCommand::Status(TtyCode::TTYC_SWD, path.as_bytes()));
        }
    }

    fn set_progress_bar(core: &CoreState, key: ClientKey) {
        let progress = core.with_registry_mut(|registry| {
            let window = registry.client_current_window(key)?;
            let progress = registry
                .pane(window.active_key()?)?
                .base()
                .progress_bar;
            let client = registry
                .client_mut(key)
                .expect("progress client disappeared");
            if progress.state
                == client
                    .progress_bar
                    .state
                && progress.progress
                    == client
                        .progress_bar
                        .progress
            {
                return None;
            }
            client.progress_bar = progress;
            Some(progress)
        });
        if let Some(progress) = progress {
            dispatch_client_tty_output(core, key, TtyOutputCommand::Progress(&progress));
        }
    }

    fn attached_lost(core: &CoreState, lost_key: ClientKey) {
        crate::log_debug!("lost attached client {:?}", lost_key);
        for window_key in core
            .windows()
            .keys()
        {
            let newest = core.with_registry(|registry| {
                let window = registry.window(window_key)?;
                if window.latest != Some(lost_key) {
                    return None;
                }
                let mut newest = None;
                for key in registry.client_keys() {
                    if key == lost_key {
                        continue;
                    }
                    let Some(current) = registry.client_current_window(key) else {
                        continue;
                    };
                    if current.key != Some(window_key) {
                        continue;
                    }
                    let candidate = registry
                        .client(key)
                        .expect("active candidate");
                    let activity = (
                        candidate
                            .activity_time
                            .tv_sec,
                        candidate
                            .activity_time
                            .tv_usec,
                    );
                    if newest.is_none_or(|(_, time)| activity > time) {
                        newest = Some((key, activity));
                    }
                }
                newest.map(|(key, _)| key)
            });
            if let Some(key) = newest {
                Self::update_latest(core, key);
            }
        }
    }

    fn dispatch_shell(core: &CoreState, key: ClientKey) {
        let mut shell = option_string(core, OptionOwner::GlobalSession, b"default-shell");
        if !checkshell(&shell) {
            shell = _PATH_BSHELL[.._PATH_BSHELL.len() - 1]
                .iter()
                .map(|&byte| byte as u8)
                .collect();
        }
        let shell = build_c_string_or_fatal(|writer| writer.bytes(&shell));
        let peer_id = core.with_registry(|registry| {
            registry
                .client(key)
                .expect("shell client disappeared")
                .peer
                .expect("live client is missing its peer")
        });
        core.server_state()
            .with_process(|process| {
                if let Some(peer) = process.peer_mut(peer_id) {
                    let _ = peer.send(MessageType::MSG_SHELL, shell.as_bytes_with_nul(), None);
                }
            });
        core.server_state()
            .with_process(|process| proc_kill_peer(process, peer_id));
    }

    fn control_flag(&mut self, name: &[u8]) -> ClientFlags {
        if name == b"pause-after" {
            self.pause_age = 0;
            return ClientFlags::CONTROL_PAUSE_AFTER;
        }
        match name {
            b"no-output" => return ClientFlags::CONTROL_NO_OUTPUT,
            b"wait-exit" => return ClientFlags::CONTROL_WAIT_EXIT,
            b"new-layouts" => return ClientFlags::CONTROL_NEW_LAYOUTS,
            _ => {}
        }
        let Some(value) = name.strip_prefix(b"pause-after=") else {
            return ClientFlags::empty();
        };
        let Some(age) = crate::terminal::tty_keys::scan_unsigned_prefix(value) else {
            return ClientFlags::empty();
        };
        // Wraps like C: pause-after is an external u_int, stored as milliseconds.
        self.pause_age = age.wrapping_mul(1000);
        ClientFlags::CONTROL_PAUSE_AFTER
    }

    fn handle_menu_key(core: &CoreState, client_key: ClientKey, event: &mut KeyEvent) -> bool {
        let target = core.with_registry(|registry| {
            let window = registry.client_current_window(client_key)?;
            window
                .menu
                .as_ref()?;
            let client = registry
                .client(client_key)
                .expect("menu client");
            Some((
                window
                    .key
                    .expect("menu window key"),
                client
                    .tty
                    .viewport()
                    .area,
            ))
        });
        let Some((window_key, view)) = target else { return false };
        let mut new_event = event.clone();
        if event
            .key
            .is_mouse()
        {
            let mouse = &mut new_event.m;
            mouse.status_at = core
                .status_line()
                .at_line(client_key);
            mouse.status_lines = core
                .status_line()
                .line_size(client_key);
            let (offset_x, offset_y) = (
                view.origin
                    .x,
                view.origin
                    .y,
            );
            // A terminal mouse report can reach u32::MAX before viewport translation.
            mouse.x = mouse
                .x
                .wrapping_add(offset_x);
            if mouse.status_at == 0 {
                if mouse.y < mouse.status_lines {
                    mouse.y = u32::MAX;
                    mouse.x = mouse.y;
                } else {
                    mouse.y = (mouse.y - mouse.status_lines).wrapping_add(offset_y);
                }
            } else if mouse.status_at > 0 && mouse.y >= mouse.status_at as u32 {
                mouse.y = u32::MAX;
                mouse.x = mouse.y;
            } else {
                mouse.y = mouse
                    .y
                    .wrapping_add(offset_y);
            }
        }
        if menu_key(core, client_key, window_key, &new_event) == 1 {
            menu_close(core, window_key);
        }
        true
    }

    pub(crate) fn has_overlay(&self) -> bool {
        self.overlay
            .is_some()
    }

    fn check_modes(core: &CoreState, client_key: ClientKey) {
        let panes = core.with_registry(|registry| {
            let client = registry.client(client_key)?;
            if client
                .flags
                .intersects(ClientFlags::CONTROL | ClientFlags::SUSPENDED)
                || !client
                    .flags
                    .contains(ClientFlags::REDRAW_STATUS)
            {
                return None;
            }
            let window = registry.client_current_window(client_key)?;
            registry.window_pane_keys(
                window
                    .key
                    .expect("client window missing key"),
            )
        });
        let Some(panes) = panes else { return };
        for pane in panes {
            let mode_id = core.with_registry(|registry| {
                registry
                    .pane(pane)
                    .and_then(Pane::current_mode_id)
            });
            if let Some(mode_id) = mode_id {
                core.modes()
                    .with_mode(mode_id, |mode| mode.update());
            }
        }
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

pub use crate::config::key_string::Key;
use crate::config::key_string::KeyModifiers;
use crate::config::key_string::{KeyType, MouseLocation};
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{_PATH_BSHELL, _PATH_TTY, X_OK};
pub use crate::platform::libc_bindings::{VIS_CSTYLE, VIS_NOSLASH, VIS_OCTAL};

#[path = "appearance.rs"]
mod appearance;
#[path = "attachment.rs"]
mod attachment;
#[path = "client_keys.rs"]
mod client_keys;
#[path = "client_paste.rs"]
mod client_paste;
#[path = "clipping.rs"]
mod clipping;
#[path = "commands.rs"]
mod commands;
#[path = "flags.rs"]
mod flags;
#[path = "identify.rs"]
mod identify;
#[path = "keys.rs"]
mod keys;
#[path = "lifecycle.rs"]
mod lifecycle;
#[path = "messages.rs"]
mod messages;
#[path = "mouse.rs"]
mod mouse;
#[path = "notifications.rs"]
mod notifications;
#[path = "output.rs"]
mod output;
#[path = "overlay.rs"]
mod overlay;
#[path = "pane_maintenance.rs"]
mod pane_maintenance;
#[path = "redraw.rs"]
mod redraw;
#[path = "terminal_state.rs"]
mod terminal_state;
#[path = "turn.rs"]
mod turn;
#[path = "types.rs"]
mod types;

pub use appearance::*;
pub use attachment::*;
pub use client_keys::*;
use client_paste::*;
pub use clipping::*;
use commands::*;
pub use flags::*;
use identify::*;
pub(crate) use keys::*;
pub use lifecycle::*;
pub(crate) use messages::*;
use mouse::*;
use notifications::*;
pub(crate) use output::*;
pub use overlay::*;
pub use pane_maintenance::server_client_remove_pane;
use pane_maintenance::*;
use redraw::*;
use terminal_state::*;
pub(crate) use turn::*;
pub use types::*;

/// Short state access by client identity; closures may only inspect or commit fields, never re-enter.
pub(crate) struct ClientView<'a> {
    core: &'a CoreState,
    key: ClientKey,
}

impl<'a> ClientView<'a> {
    /// Binds a client identity to the borrowed role root without retaining a client borrow.
    pub(crate) fn new(core: &'a CoreState, key: ClientKey) -> Self {
        Self {
            core,
            key,
        }
    }

    /// A nonempty TMUX environment value is nested only when this client's tty matches a live pane.
    pub(crate) fn is_nested(&self) -> bool {
        self.core
            .with_registry(|registry| {
                let client = registry
                    .client(self.key)
                    .expect("nested-check client disappeared");
                let Some(entry) = client
                    .environ
                    .find(b"TMUX")
                else {
                    return false;
                };
                let Some(value) = entry.value() else { return false };
                if value.is_empty() {
                    return false;
                }
                registry
                    .pane_keys()
                    .any(|key| {
                        let pane = registry
                            .pane(key)
                            .expect("indexed pane disappeared");
                        pane.tty
                            .as_slice()
                            == client.tty_name()
                    })
            })
    }

    /// Commits attachment first, then refreshes focus, sizing, alerts and notifications in tmux order.
    pub(crate) fn set_session(&self, session: Option<SessionKey>) {
        let core = self.core;
        let key = self.key;
        let (previous, previous_window) = core.with_registry_mut(|registry| {
            let previous = registry
                .client_session(key)
                .and_then(|session| session.key);
            let previous_window = previous
                .and_then(|session| {
                    registry
                        .session(session)?
                        .current_key()
                })
                .and_then(|link| {
                    registry
                        .winlink(link)?
                        .window_key()
                });
            registry
                .client_mut(key)
                .expect("attached client disappeared")
                .commit_attachment(previous, session);
            (previous, previous_window)
        });
        if previous_window.is_some() {
            window_update_focus(core, previous_window);
        }
        if let Some(session) = session {
            let window = core.with_registry_mut(|registry| {
                let attached = registry
                    .session(session)
                    .expect("attached session disappeared");
                let link = attached
                    .current_key()
                    .expect("attached session has no current window");
                let current = registry
                    .winlink(link)
                    .expect("current link disappeared");
                let window = current
                    .window_key()
                    .expect("current link has no window");
                registry
                    .window_mut(window)
                    .expect("attached window disappeared")
                    .latest = Some(key);
                window
            });
            recalculate_sizes(core);
            window_update_focus(core, Some(window));
            core.sessions()
                .update_activity(session, None);
            core.sessions()
                .theme_changed(session);
            core.with_registry_mut(|registry| {
                let attached = registry
                    .session_mut(session)
                    .expect("attached session disappeared");
                attached.set_attached_time();
                let link = attached
                    .current_key()
                    .expect("attached session has no current window");
                registry
                    .winlink_mut(link)
                    .expect("current link disappeared")
                    .flags &= !WINLINK_ALERTFLAGS;
            });
            alerts_check_session(core, session);
            TtyViewport::update_client(core, key);
            status_timer_start(core, key);
            server_client_fire_session_changed(core, key, previous);
            self.update(Client::request_redraw);
        }
        crate::app::server_actions::ServerActions::new(core).check_unattached();
        crate::app::server_socket::ServerSocket::new(core).update();
    }

    /// Commits every named flag before notifying the peer; an established read-only flag cannot be cleared.
    pub(crate) fn set_flags(&self, flags: &[u8]) {
        let bits = self.update(|client| {
            for entry in flags.split(|byte| *byte == b',') {
                let (remove, name) = match entry.strip_prefix(b"!") {
                    Some(name) => (true, name),
                    None => (false, entry),
                };
                let mut flag = if client
                    .flags
                    .contains(ClientFlags::CONTROL)
                {
                    client.control_flag(name)
                } else {
                    ClientFlags::empty()
                };
                match name {
                    b"read-only" => flag = ClientFlags::READ_ONLY,
                    b"ignore-size" => flag = ClientFlags::IGNORE_SIZE,
                    b"no-detach-on-destroy" => flag = ClientFlags::NO_DETACH_ON_DESTROY,
                    _ => {}
                }
                if flag.is_empty() {
                    continue;
                }
                crate::log_debug!("client {} set flag {}", LogBytes(client.name()), LogBytes(name));
                if remove {
                    if client
                        .flags
                        .contains(ClientFlags::READ_ONLY)
                    {
                        flag.remove(ClientFlags::READ_ONLY);
                    }
                    client
                        .flags
                        .remove(flag);
                } else {
                    client
                        .flags
                        .insert(flag);
                }
                if flag == ClientFlags::CONTROL_NO_OUTPUT {
                    client
                        .control_state_mut()
                        .expect("control client missing state")
                        .reset_offsets();
                }
            }
            client
                .flags
                .bits()
        });
        let _ = self.send(MessageType::MSG_FLAGS, &bits.to_ne_bytes());
    }

    /// Reads client state during a short registry borrow; the closure must not re-enter the registry.
    pub(crate) fn read<R>(&self, read: impl FnOnce(&Client) -> R) -> R {
        self.core
            .with_registry(|registry| {
                read(
                    registry
                        .client(self.key)
                        .expect("registered client disappeared"),
                )
            })
    }

    /// Commits client state during a short registry borrow; effects must run after the closure returns.
    pub(crate) fn update<R>(&self, update: impl FnOnce(&mut Client) -> R) -> R {
        self.core
            .with_registry_mut(|registry| {
                update(
                    registry
                        .client_mut(self.key)
                        .expect("registered client disappeared"),
                )
            })
    }

    /// Queues a peer frame after the client borrow ends; transport failure remains the caller's decision.
    pub(crate) fn send(&self, message_type: MessageType, payload: &[u8]) -> Result<(), ()> {
        let peer = self
            .read(Client::peer_id)
            .ok_or(())?;
        self.core
            .server_state()
            .with_process(|process| {
                let peer = process
                    .peer_mut(peer)
                    .ok_or(())?;
                peer.send(message_type, payload, None)
                    .map_err(|_| ())
            })
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// A named registered session with status and locking disabled, created through the safe domain API.
    pub(crate) fn session(core: &CoreState, name: &[u8]) -> SessionKey {
        let mut options = Box::new(crate::config::options::OptionStore::new(Some(
            crate::config::options::OptionScope::SESSION,
        )));
        options.set_number(b"status", 0);
        options.set_number(b"lock-after-time", 0);
        let key = core
            .sessions()
            .create(crate::mux::session::SessionInit {
                prefix: None,
                name: Some(name),
                cwd: None,
                environment: Box::default(),
                options,
                termios: None,
            });
        core.with_registry_mut(|registry| registry.unpin_session(key))
            .unwrap();
        key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod control_pause {
        use super::*;

        /// Given external unsigned prefixes, when configuring pause-after, then C signs, saturation and trailing bytes remain valid.
        #[test]
        fn pause_age_keeps_scanf_unsigned_prefix_rules() {
            // Given
            let cases: [(&[u8], Option<u32>); 8] = [
                (b"pause-after= 12ms", Some(12_000)),
                (b"pause-after=\t+3x", Some(3_000)),
                (b"pause-after=-1tail", Some(u32::MAX.wrapping_mul(1_000))),
                (b"pause-after=4294967296", Some(0)),
                (b"pause-after=18446744073709551616", Some(u32::MAX.wrapping_mul(1_000))),
                (b"pause-after=-18446744073709551616", Some(u32::MAX.wrapping_mul(1_000))),
                (b"pause-after=-18446744073709551615", Some(1_000)),
                (b"pause-after=+", None),
            ];
            for (name, expected) in cases {
                let mut client = Client::empty();
                client.pause_age = 7;
                // When
                let flag = client.control_flag(name);
                // Then
                assert_eq!(
                    flag,
                    if expected.is_some() {
                        ClientFlags::CONTROL_PAUSE_AFTER
                    } else {
                        ClientFlags::empty()
                    },
                    "{name:?}"
                );
                assert_eq!(client.pause_age, expected.unwrap_or(7), "{name:?}");
            }
        }
    }

    mod state {
        use super::*;

        /// Given a new client, when its owned state is inspected, then no attachment, overlay or key table exists.
        #[test]
        fn empty_client_has_no_pending_owned_state() {
            // Given
            let client = Client::empty();
            // When / Then
            assert_eq!(client.session_key(), None, "new client is attached");
            assert_eq!(client.last_session_key(), None, "new client retains a session");
            assert!(
                client
                    .key_table_ref()
                    .is_none(),
                "new client retains a key table"
            );
            assert!(!client.has_overlay(), "new client has an overlay");
            assert_eq!(
                client
                    .keys
                    .last_key(),
                Key::default(),
                "last key differs from zero-filled C state"
            );
        }

        /// Given a client with an active table, when a reference is cloned and the client clears its table,
        /// then the snapshot remains usable and the client releases its reference.
        #[test]
        fn clearing_key_table_keeps_a_callback_snapshot_alive() {
            // Given
            let _core = crate::app::core::test_core();
            let mut client = Client::empty();
            client
                .set_key_table(KeyTableRef::lookup(&_core, b"root", true).expect("root table was not created"));
            let snapshot = client
                .key_table_ref()
                .expect("client table was not assigned");
            // When
            client.clear_key_table();
            // Then
            assert!(
                client
                    .key_table_ref()
                    .is_none(),
                "client kept its cleared table"
            );
            assert_eq!(
                snapshot
                    .table()
                    .name(),
                b"root",
                "callback snapshot lost its table"
            );
        }
    }

    mod key_tables {
        use super::*;

        /// Given an unattached client, when selecting its default table, then root is used and snapshots survive.
        #[test]
        fn default_table_returns_to_root_without_invalidating_the_previous_table() {
            // Given
            let core = crate::app::core::test_core();
            let mut client = Client::empty();
            client.use_key_table(&core, Some(b"custom-\xff"));
            let previous = client
                .key_table_ref()
                .expect("custom table missing");
            // When
            client.use_key_table(&core, None);
            // Then
            let current = client
                .key_table_ref()
                .expect("default table missing");
            assert_eq!(
                current
                    .table()
                    .name(),
                b"root",
                "default table changed"
            );
            assert_eq!(
                previous
                    .table()
                    .name(),
                b"custom-\xff",
                "snapshot changed"
            );
            assert!(client.is_default_key_table(&core, current.table()), "root was not the default");
        }
    }

    mod detachment {
        use super::*;

        /// Given an attached client with a byte session name, when detaching, then the message and name are retained.
        #[test]
        fn detach_keeps_message_type_and_raw_session_name_until_exit() {
            // Given
            let core = crate::app::core::test_core();
            let session = test_support::session(&core, b"work-\xff");
            let mut client = Client::empty();
            client.core_handle = Some(core.handle());
            client.session = Some(session);
            // When
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(Box::new(client))
                    .unwrap_or_else(|_| panic!("client fixture"))
            });
            crate::app::server_actions::ServerActions::new(&core)
                .detach_client(key, MessageType::MSG_DETACHKILL);
            let client = core.with_registry_mut(|registry| {
                assert!(registry.detach_client(key));
                assert_eq!(registry.unpin_client(key), Ok(0));
                registry
                    .remove_client(key)
                    .expect("detached client fixture")
            });
            // Then
            assert!(
                client
                    .flags
                    .contains(ClientFlags::EXIT),
                "detach did not request exit"
            );
            assert_eq!(client.exit_type, ClientExitType::Detach, "exit kind changed");
            assert_eq!(
                client
                    .exit_msgtype
                    .0,
                MessageType::MSG_DETACHKILL.0,
                "detach message changed"
            );
            assert_eq!(client.exit_session, b"work-\xff", "session name changed");
            assert!(
                client
                    .session_key()
                    .is_some(),
                "detach cleared attachment before exit"
            );
        }

        /// Given a client already exiting, when a second detach arrives, then its existing exit is not replaced.
        #[test]
        fn repeated_detach_does_not_replace_the_pending_exit() {
            // Given
            let core = crate::app::core::test_core();
            let session = test_support::session(&core, b"work");
            let mut client = Client::empty();
            client.core_handle = Some(core.handle());
            client.session = Some(session);
            client
                .flags
                .insert(ClientFlags::EXIT);
            // When
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_client(Box::new(client))
                    .unwrap_or_else(|_| panic!("client fixture"))
            });
            crate::app::server_actions::ServerActions::new(&core)
                .detach_client(key, MessageType::MSG_DETACHKILL);
            let client = core.with_registry_mut(|registry| {
                assert!(registry.detach_client(key));
                assert_eq!(registry.unpin_client(key), Ok(0));
                registry
                    .remove_client(key)
                    .expect("detached client fixture")
            });
            // Then
            assert_eq!(client.exit_type, ClientExitType::Return, "pending exit was replaced");
            assert!(
                client
                    .exit_session
                    .is_empty(),
                "second detach stored a session name"
            );
        }
    }

    /// Registers a named client whose terminal and owner share the same stable identity.
    fn register_test_client(core: &CoreState, name: &[u8]) -> ClientKey {
        let mut owner = Box::new(Client::empty());
        owner.name = Some(BString::from(name));
        owner.core_handle = Some(core.handle());
        let key = core
            .with_registry_mut(|registry| registry.try_insert_client(owner))
            .unwrap_or_else(|_| panic!("test client registry is full"));
        core.with_registry_mut(|registry| {
            registry
                .client_mut(key)
                .unwrap()
                .set_registry_identity(core.handle(), key);
        });
        key
    }

    fn remove_test_client(core: &CoreState, key: ClientKey) {
        let owner = core.with_registry_mut(|registry| {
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
        let first = register_test_client(&core, b"first");
        let removed = register_test_client(&core, b"removed");
        let third = register_test_client(&core, b"third");
        let fourth = register_test_client(&core, b"fourth");
        let mut events = Vec::new();

        for key in active_client_keys(&core) {
            let name = core.with_registry(|registry| {
                registry
                    .client(key)
                    .unwrap()
                    .name()
                    .to_vec()
            });
            events.push(name.clone());
            if name == b"first" {
                remove_test_client(&core, removed);
                events.push(b"removed-second".to_vec());
            }
        }

        assert_eq!(
            events,
            [b"first".to_vec(), b"removed-second".to_vec(), b"third".to_vec(), b"fourth".to_vec(),],
        );
        assert!({
            core.with_registry(|registry| {
                registry
                    .client(removed)
                    .is_none()
            })
        });

        for key in [first, third, fourth] {
            remove_test_client(&core, key);
        }
    }

    /// Given accepted clients, when the first detaches the second and removes the third,
    /// then iteration skips both while retaining acceptance order.
    #[test]
    fn active_client_iteration_skips_clients_detached_or_removed_mid_loop() {
        // Given
        let core = crate::app::core::test_core();
        let first = register_test_client(&core, b"first");
        let second = register_test_client(&core, b"second");
        let third = register_test_client(&core, b"third");
        let fourth = register_test_client(&core, b"fourth");
        let mut visited = Vec::new();

        // When
        for key in active_client_keys(&core) {
            let name = core.with_registry(|registry| {
                let client = registry
                    .client(key)
                    .unwrap();
                client
                    .name()
                    .to_vec()
            });
            if name == b"first" {
                core.with_registry_mut(|registry| assert!(registry.detach_client(second)));
                remove_test_client(&core, third);
            }
            visited.push(name);
        }

        // Then
        assert_eq!(visited, [b"first".to_vec(), b"fourth".to_vec()]);
        assert!(core.with_registry(|registry| {
            registry
                .client(second)
                .is_some()
        }));
        assert!(core.with_registry(|registry| {
            registry
                .client(third)
                .is_none()
        }));

        let detached = core.with_registry_mut(|registry| {
            assert_eq!(registry.unpin_client(second), Ok(0));
            registry
                .remove_client(second)
                .expect("detached second client")
        });
        drop(detached);
        for key in [first, fourth] {
            remove_test_client(&core, key);
        }
    }

    #[test]
    fn opening_a_non_terminal_returns_raw_error_bytes() {
        let core = crate::app::core::test_core();
        let key = core.with_registry_mut(|registry| {
            registry
                .try_insert_client(Box::new(Client::empty()))
                .unwrap_or_else(|_| panic!("test client registry is full"))
        });

        let error = server_client_open(&core, key).expect_err("non-terminal client opened");

        assert_eq!(error, b"not a terminal");
    }
}
