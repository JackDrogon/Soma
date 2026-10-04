use crate::app::core::{CoreHandle, CoreState, DeferredFree};
use crate::app::file::{ClientFiles, file_read_data, file_read_done, file_write_done, file_write_ready};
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
use crate::error::{ClientError, Code, Error, IpcError};
use crate::format::{FormatFlags, FormatTag, FormatTree, format_lost_client};
use crate::ipc::messages::CommandMessage;
use crate::ipc::owned::PeerMessage;
use crate::mux::model::{ClientKey, FileScope, SessionKey, WindowKey};
pub use crate::mux::session::Session;
use crate::mux::window::PaneFlags;
pub use crate::mux::window::{Pane, PaneBorderLines};
use crate::mux::{PaneId, SessionId};
pub use crate::process::proc::MessageType;
use crate::process::proc::{PeerDispatch, PeerId, PeerSender, Process};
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
use crate::ui::status::status_handle_deadline;
use bstr::{BStr, BString};
use nix::unistd::Pid;
use std::collections::VecDeque;
use std::os::fd::{AsFd, AsRawFd, OwnedFd, RawFd};
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

use crate::command::cmd::{ArgValue, CmdEntryFlags, CmdFlow, CmdResult};
use crate::command::cmd_parse::cmd_parse_from_arguments;
pub use crate::config::key_bindings::{KeyBinding, KeyTableRef};
pub use crate::control::ControlState;
use crate::terminal::input::{InputRequestId, input_cancel_requests, input_handle_deadline};
pub use crate::terminal::tty::TtyCode;
pub use crate::ui::prompt::Prompt;
pub use crate::ui::screen_redraw::RedrawScene;

use crate::events::{Events, Notification, NotificationData};
use crate::geometry::Point;
use crate::mux::alerts::Alerts;
use crate::mux::resize::WindowResizes;

use crate::mux::window::PanePrompts;
use crate::mux::window_visible::window_visible_ranges;
use crate::ui::menu::{menu_close, menu_key};
use crate::ui::popup::PopupState;
use crate::ui::screen_redraw::ScreenRedraw;

use crate::app::log::{LogBytes, log_get_level};
use crate::app::server_actions::ServerActions;
use crate::app::tmux::checkshell;
use crate::command::cmd_queue::cmdq_get_error;
use crate::config::cfg::{ConfigState, start_cfg};
use crate::mux::window_visible::window_position_is_visible;
use crate::platform::bytes::{build_c_string, c_string_bytes};
use crate::terminal::colour::{Colour, ThemeColour};
use crate::terminal::tty_features::{TerminalFeatures, default_features, tty_get_features, tty_parse_features};
use jiff::Timestamp;

/// A peer frame was not queued; the caller decides whether to report or ignore the rejection.
pub(crate) struct ClientSendFailed;

pub struct Client {
    name: Option<BString>,
    peer: Option<PeerSender>,
    peer_uid: u32,
    peer_gid: u32,
    user: Option<BString>,
    control_state: Option<Box<ControlState>>,
    pause_age: u32,
    pid: Pid,
    /// The TTY root's descriptor, aliased for the terminal code that still
    /// asks the client for it. This is a borrow and never an owner: it is set
    /// once the resource table has taken stdin, and cleared when that resource
    /// closes.
    fd: Option<RawFd>,
    identified: IdentifiedDescriptors,
    retval: i32,
    creation_time: Timestamp,
    activity_time: Timestamp,
    last_activity_time: Timestamp,
    environ: Environment,
    title: Option<BString>,
    path: Option<BString>,
    cwd: Option<BString>,
    progress_bar: ProgressBar,
    term_name: Option<BString>,
    term_features: TerminalFeatures,
    term_nofeatures: TerminalFeatures,
    term_type: Option<BString>,
    term_caps: Vec<BString>,
    ttyname: Option<BString>,
    tty: Tty,
    written: usize,
    discarded: usize,
    redraw: usize,
    redraw_scene: Option<Box<RedrawScene>>,
    repeat_deadline_order: Option<DeadlineDispatchOrder>,
    click_deadline_order: Option<DeadlineDispatchOrder>,
    click_location: Option<MouseLocation>,
    click_pane: Option<PaneId>,
    exit_deadline_order: Option<DeadlineDispatchOrder>,
    click_button: u32,
    click_event: MouseEvent,
    status: StatusLine,
    status_deadline_order: Option<DeadlineDispatchOrder>,
    format_cycle_deadline_order: Option<DeadlineDispatchOrder>,
    theme: ClientTheme,
    /// Parser-owned requests awaiting replies from this client's terminal.
    input_requests: VecDeque<InputRequestId>,
    flags: ClientFlags,
    exit_type: ClientExitType,
    exit_msgtype: Option<MessageType>,
    exit_session: BString,
    exit_message: Option<BString>,
    keys: ClientKeys,
    paste: ClientPaste,
    message_ignore_keys: bool,
    message_ignore_styles: bool,
    /// The status-line message this client is showing, owned here for as long
    /// as it is shown. `None` is "no message", which is what the status line
    /// tests before drawing; a message that happens to be empty is still a
    /// message, so it is `Some` with empty contents.
    message_string: Option<BString>,
    message_deadline_order: Option<DeadlineDispatchOrder>,
    prompt: Option<Box<Prompt>>,
    session: Option<SessionKey>,
    last_session: Option<SessionKey>,
    /// Resolved value of each `ThemeColour`; never itself a theme colour.
    theme_colours: [Colour; ThemeColour::COUNT],
    pan_window: Option<WindowKey>,
    pan: Point,
    overlay: Option<Box<PopupState>>,
    overlay_deadline_order: Option<DeadlineDispatchOrder>,
    source_file_depth: usize,
    clipboard_panes: Vec<u32>,
    core_handle: Option<CoreHandle>,
    model_key: Option<ClientKey>,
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
            peer_uid: u32::MAX,
            peer_gid: u32::MAX,
            user: None,
            control_state: None,
            pause_age: 0,
            pid: Pid::from_raw(0),
            fd: Some(0),
            identified: IdentifiedDescriptors::default(),
            retval: 0,
            creation_time: Timestamp::UNIX_EPOCH,
            activity_time: Timestamp::UNIX_EPOCH,
            last_activity_time: Timestamp::UNIX_EPOCH,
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
            exit_msgtype: None,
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
            pan: Point::default(),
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

    /// Commits the identified name, using the process identity when no terminal name was supplied.
    fn identify_name(&mut self, terminal_name: Option<BString>) {
        self.name = Some(terminal_name.unwrap_or_else(|| format!("client-{}", self.pid).into()));
        crate::log_debug!("client {self:p} name is {}", LogBytes(self.name()));
    }

    pub(crate) fn tty_name(&self) -> &[u8] {
        self.ttyname
            .as_ref()
            .map_or(b"", |name| name.as_slice())
    }

    pub(crate) fn peer_id(&self) -> Option<PeerId> {
        self.peer
            .as_ref()
            .map(PeerSender::id)
    }

    pub(crate) fn peer_sender(&self) -> Option<PeerSender> {
        self.peer
            .clone()
    }

    /// The immutable user identity captured when the peer was accepted.
    pub(crate) fn peer_uid(&self) -> u32 {
        self.peer_uid
    }

    /// The immutable group identity captured when the peer was accepted.
    pub(crate) fn peer_gid(&self) -> u32 {
        self.peer_gid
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

    /// Borrows control state and diagnostic identity without cloning the client's name.
    pub(crate) fn control_state_with_identity(&mut self) -> Option<(&mut ControlState, &[u8], Pid)> {
        let state = self
            .control_state
            .as_deref_mut()?;
        let name = self
            .name
            .as_ref()
            .map_or(b"".as_slice(), |name| name.as_slice());
        Some((state, name, self.pid))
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

    /// Selects a named table after the caller has resolved the session's default outside its client borrow.
    pub(crate) fn use_key_table(&mut self, core: &CoreState, name: &[u8]) {
        self.keys
            .set_table(ClientKeys::activate_table(core, name));
    }

    fn key_table_activity_diff(&self) -> u64 {
        self.keys
            .activity_diff(self.activity_time)
    }

    fn is_bracket_paste(&mut self, core: &CoreState, key: Key) -> bool {
        let name = self
            .name
            .as_ref()
            .map_or(b"".as_slice(), |name| name.as_slice());
        self.paste
            .is_bracket_paste(core, &mut self.flags, key, name)
    }

    fn is_assume_paste(&mut self, core: &CoreState, threshold: i64) -> bool {
        if self
            .flags
            .intersects(ClientFlags::BRACKET_PASTING)
        {
            return false;
        }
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

    fn repeat_time(&self, binding: &KeyBinding, repeat: u32, initial: u32) -> u32 {
        if !binding.repeat() || repeat == 0 {
            return 0;
        }
        let continuing_repeat = self
            .flags
            .intersects(ClientFlags::REPEAT)
            && binding.key()
                == self
                    .keys
                    .last_key();
        if initial != 0 && !continuing_repeat {
            return initial;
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
        core.arm(
            owner,
            DeadlineKind::ClientExit,
            self.exit_deadline_order
                .expect("client missing exit deadline order"),
            Instant::now() + Duration::from_secs(10),
        );
    }

    fn update_latest(core: &CoreState, key: ClientKey) {
        let window = core.with_registry_mut(|registry| {
            let window = registry
                .client_current_window(key)?
                .key()
                .expect("current window key");
            let owner = registry
                .window_mut(window)
                .expect("current window is live");
            if owner.latest_client() == Some(key) {
                return None;
            }
            owner.set_latest_client(Some(key));
            Some(window)
        });
        let Some(window) = window else { return };
        let owner = OptionOwner::Window(window);
        if crate::mux::resize::WindowSizePolicy::from(option_number(core, owner, b"window-size"))
            == crate::mux::resize::WindowSizePolicy::Latest
        {
            WindowResizes::new(core).recalculate(window, false);
        }
        Events::new(core).fire(Notification::ClientActive(NotificationData::for_client(core, key)));
    }

    /// Releases the client's counted key-table reference at client teardown.
    pub fn clear_key_table(&mut self) {
        self.keys
            .clear_table();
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
                .key()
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
                .key()
                .expect("client last session must be registered")
        });
    }

    /// Returns the stored pan-window key without checking whether it still resolves.
    pub(crate) fn pan_window_key(&self) -> Option<WindowKey> {
        self.pan_window
    }

    pub(crate) fn set_pan_window_key(&mut self, window: Option<WindowKey>) {
        self.pan_window = window;
    }
}

impl Client {
    pub(crate) fn tty(&self) -> &Tty {
        &self.tty
    }

    pub(crate) fn tty_mut(&mut self) -> &mut Tty {
        &mut self.tty
    }

    pub(crate) fn status_line(&self) -> &StatusLine {
        &self.status
    }

    pub(crate) fn status_line_mut(&mut self) -> &mut StatusLine {
        &mut self.status
    }

    pub(crate) fn overlay(&self) -> Option<&PopupState> {
        self.overlay
            .as_deref()
    }

    pub(crate) fn overlay_screen<R>(&self, read: impl FnOnce(&Screen, Point) -> R) -> Option<R> {
        self.overlay()
            .map(|overlay| overlay.with_screen_cursor(read))
    }

    pub(crate) fn overlay_mut(&mut self) -> Option<&mut PopupState> {
        self.overlay
            .as_deref_mut()
    }

    pub(crate) fn input_requests_mut(&mut self) -> &mut VecDeque<InputRequestId> {
        &mut self.input_requests
    }

    pub(crate) fn take_redraw_scene(&mut self) -> Option<Box<RedrawScene>> {
        self.redraw_scene
            .take()
    }

    pub(crate) fn cache_redraw_scene(&mut self, scene: Box<RedrawScene>) {
        self.redraw_scene = Some(scene);
    }

    pub(crate) fn key(&self) -> Option<ClientKey> {
        self.model_key
    }

    pub(crate) fn pid(&self) -> Pid {
        self.pid
    }

    pub(crate) fn user(&self) -> Option<&BStr> {
        self.user
            .as_ref()
            .map(|user| BStr::new(user.as_slice()))
    }

    pub(crate) fn cwd(&self) -> Option<&BStr> {
        self.cwd
            .as_ref()
            .map(|cwd| BStr::new(cwd.as_slice()))
    }

    pub(crate) fn environ(&self) -> &Environment {
        &self.environ
    }

    pub(crate) fn creation_time(&self) -> Timestamp {
        self.creation_time
    }

    pub(crate) fn activity_time(&self) -> Timestamp {
        self.activity_time
    }

    pub(crate) fn touch_activity(&mut self, time: Timestamp) {
        self.activity_time = time;
    }

    /// Records the preceding key timestamp before committing this input's activity.
    pub(crate) fn record_key_activity(&mut self, time: Timestamp) {
        self.last_activity_time = self.activity_time;
        self.activity_time = time;
    }

    pub(crate) fn theme(&self) -> ClientTheme {
        self.theme
    }

    pub(crate) fn theme_colours(&self) -> &[Colour; ThemeColour::COUNT] {
        &self.theme_colours
    }

    pub(crate) fn term_name(&self) -> Option<&BStr> {
        self.term_name
            .as_ref()
            .map(|name| BStr::new(name.as_slice()))
    }

    pub(crate) fn term_type(&self) -> Option<&BStr> {
        self.term_type
            .as_ref()
            .map(|name| BStr::new(name.as_slice()))
    }

    pub(crate) fn term_caps(&self) -> &[BString] {
        &self.term_caps
    }

    pub(crate) fn written(&self) -> usize {
        self.written
    }

    pub(crate) fn discarded(&self) -> usize {
        self.discarded
    }

    pub(crate) fn pause_age(&self) -> u32 {
        self.pause_age
    }

    pub(crate) fn source_file_depth(&self) -> usize {
        self.source_file_depth
    }

    pub(crate) fn status_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.status_deadline_order
    }

    pub(crate) fn format_cycle_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.format_cycle_deadline_order
    }

    pub(crate) fn message_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.message_deadline_order
    }

    pub(crate) fn message_string(&self) -> Option<&BStr> {
        self.message_string
            .as_ref()
            .map(|message| BStr::new(message.as_slice()))
    }

    pub(crate) fn message_ignore_styles(&self) -> bool {
        self.message_ignore_styles
    }

    pub(crate) fn message_ignore_keys(&self) -> bool {
        self.message_ignore_keys
    }

    pub(crate) fn exit_status(&self) -> i32 {
        self.retval
    }

    pub(crate) fn exit_type(&self) -> ClientExitType {
        self.exit_type
    }

    pub(crate) fn exit_message(&self) -> Option<&BStr> {
        self.exit_message
            .as_ref()
            .map(|message| BStr::new(message.as_slice()))
    }

    pub(crate) fn fd(&self) -> Option<RawFd> {
        self.fd
    }

    pub(crate) fn effective_features(&self) -> TerminalFeatures {
        self.term_features
            .difference(self.term_nofeatures)
    }

    /// Keeps explicit exclusions alongside additions, using the caller's existing list separator.
    pub(crate) fn add_terminal_features(&mut self, names: &[u8], separators: &[u8]) {
        tty_parse_features(names, separators, &mut self.term_features, Some(&mut self.term_nofeatures));
    }

    /// Features as added, before explicit exclusions are removed (C `c->term_features`).
    pub(crate) fn term_features(&self) -> TerminalFeatures {
        self.term_features
    }

    /// Adds the built-in features for a terminal identified by its reply name and version.
    pub(crate) fn apply_default_features(&mut self, name: &[u8], version: u32) {
        default_features(name, version, &mut self.term_features, &mut self.term_nofeatures);
    }

    pub(crate) fn set_term_type(&mut self, term_type: BString) {
        self.term_type = Some(term_type);
    }

    /// The name the client identified with; `None` differs from an empty name in logs.
    pub(crate) fn assigned_name(&self) -> Option<&BStr> {
        self.name
            .as_ref()
            .map(|name| BStr::new(name.as_slice()))
    }

    /// Caches the user name looked up from the peer uid; later reads reuse it.
    pub(crate) fn remember_user(&mut self, user: BString) -> &BStr {
        BStr::new(
            self.user
                .insert(user)
                .as_slice(),
        )
    }

    pub(crate) fn input_requests(&self) -> &VecDeque<InputRequestId> {
        &self.input_requests
    }

    /// Shows a status message; `None` keeps the key policy of a message that waits for a key press.
    pub(crate) fn show_message(&mut self, text: BString, ignore_keys: Option<bool>, ignore_styles: bool) {
        self.message_string = Some(text);
        if let Some(ignore_keys) = ignore_keys {
            self.message_ignore_keys = ignore_keys;
        }
        self.message_ignore_styles = ignore_styles;
    }

    /// Releases the shown message, reporting whether there was one.
    pub(crate) fn clear_message(&mut self) -> bool {
        self.message_string
            .take()
            .is_some()
    }

    /// Stops showing a message; the key path remains a no-op when no message is active.
    pub(crate) fn clear_status_message(&mut self) {
        if !self.clear_message() {
            return;
        }
        // A prompt still owns the frozen terminal it shares with the message.
        if self
            .prompt
            .is_none()
        {
            self.tty
                .remove_flags(TtyFlags::NO_CURSOR | TtyFlags::FREEZE);
        }
        self.request_redraw_of(ClientFlags::ALL_REDRAW);
        self.status
            .pop_screen();
    }

    pub(crate) fn take_prompt(&mut self) -> Option<Box<Prompt>> {
        self.prompt
            .take()
    }

    pub(crate) fn set_exit_status(&mut self, code: i32) {
        self.retval = code;
    }

    pub(crate) fn request_exit(&mut self) {
        self.flags
            .insert(ClientFlags::EXIT);
    }

    /// Stores the message before requesting exit; return status and exit kind remain unchanged.
    pub(crate) fn exit_with_message(&mut self, message: BString) {
        self.exit_message = Some(message);
        self.flags
            .insert(ClientFlags::EXIT);
    }

    /// Commits detach after the root view resolves the attached session's name.
    pub(crate) fn request_detach(&mut self, message_type: MessageType, session_name: BString) {
        self.flags
            .insert(ClientFlags::EXIT);
        self.exit_type = ClientExitType::Detach;
        self.exit_msgtype = Some(message_type);
        self.exit_session = session_name;
    }

    pub(crate) fn request_shutdown_exit(&mut self) {
        self.flags
            .insert(ClientFlags::EXIT);
        self.exit_type = ClientExitType::Shutdown;
    }

    /// Adds only redraw parts; callers retain responsibility for when rendering runs.
    pub(crate) fn request_redraw_of(&mut self, parts: ClientFlags) {
        let redraw_mask = ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE;
        debug_assert!(redraw_mask.contains(parts), "non-redraw client flags requested: {parts:?}");
        self.flags
            .insert(parts);
    }

    pub(crate) fn flags(&self) -> ClientFlags {
        self.flags
    }

    /// Renders the user-visible client flags in the fixed protocol order.
    pub(crate) fn flags_text(&self) -> BString {
        let mut output = Vec::with_capacity(128);
        let mut push_flag = |label: &[u8]| {
            if !output.is_empty() {
                output.push(b',');
            }
            output.extend_from_slice(label);
        };
        for &(flag, label) in &[
            (ClientFlags::ATTACHED, b"attached".as_slice()),
            (ClientFlags::FOCUSED, b"focused"),
            (ClientFlags::CONTROL, b"control-mode"),
            (ClientFlags::IGNORE_SIZE, b"ignore-size"),
            (ClientFlags::NO_DETACH_ON_DESTROY, b"no-detach-on-destroy"),
            (ClientFlags::CONTROL_NO_OUTPUT, b"no-output"),
            (ClientFlags::CONTROL_WAIT_EXIT, b"wait-exit"),
            (ClientFlags::CONTROL_NEW_LAYOUTS, b"new-layouts"),
        ] {
            if self
                .flags
                .contains(flag)
            {
                push_flag(label);
            }
        }
        if self
            .flags
            .contains(ClientFlags::CONTROL_PAUSE_AFTER)
        {
            let mut label = b"pause-after=".to_vec();
            label.extend_from_slice(
                (self.pause_age / 1000)
                    .to_string()
                    .as_bytes(),
            );
            push_flag(&label);
        }
        for &(flag, label) in &[
            (ClientFlags::READ_ONLY, b"read-only".as_slice()),
            (ClientFlags::SUSPENDED, b"suspended"),
            (ClientFlags::UTF8, b"UTF-8"),
        ] {
            if self
                .flags
                .contains(flag)
            {
                push_flag(label);
            }
        }
        output.into()
    }

    pub(crate) fn mark_attached(&mut self, attached: bool) {
        self.flags
            .set(ClientFlags::ATTACHED, attached);
    }

    pub(crate) fn set_read_only(&mut self, read_only: bool) {
        self.flags
            .set(ClientFlags::READ_ONLY, read_only);
    }

    pub(crate) fn mark_dead(&mut self) {
        self.flags
            .insert(ClientFlags::DEAD);
    }

    pub(crate) fn mark_exited(&mut self) {
        self.flags
            .insert(ClientFlags::EXITED);
    }

    pub(crate) fn mark_utf8(&mut self) {
        self.flags
            .insert(ClientFlags::UTF8);
    }

    pub(crate) fn note_size_changed(&mut self) {
        self.flags
            .insert(ClientFlags::SIZE_CHANGED);
    }

    pub(crate) fn note_window_size_changed(&mut self) {
        self.flags
            .insert(ClientFlags::WINDOW_SIZE_CHANGED);
    }

    pub(crate) fn set_status_off(&mut self, off: bool) {
        self.flags
            .set(ClientFlags::STATUS_OFF, off);
    }

    pub(crate) fn suspend(&mut self) {
        self.flags
            .insert(ClientFlags::SUSPENDED);
    }

    pub(crate) fn resume(&mut self) {
        self.flags
            .remove(ClientFlags::SUSPENDED);
    }

    pub(crate) fn set_focused(&mut self, focused: bool) {
        self.flags
            .set(ClientFlags::FOCUSED, focused);
    }

    pub(crate) fn set_repeating(&mut self, repeating: bool) {
        self.flags
            .set(ClientFlags::REPEAT, repeating);
    }

    /// Updates the click sequence without changing its timer or saved mouse event.
    pub(crate) fn set_click_pending(&mut self, flags: ClientFlags) {
        self.flags
            .remove(ClientFlags::DOUBLE_CLICK | ClientFlags::TRIPLE_CLICK);
        self.flags
            .insert(flags);
    }

    pub(crate) fn clear_status_force(&mut self) {
        self.flags
            .remove(ClientFlags::STATUS_FORCE);
    }

    /// Commits the redraw output charge after the caller has restored terminal flags.
    pub(crate) fn finish_redraw(&mut self) -> usize {
        self.flags
            .remove(ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE);
        self.redraw = self
            .tty
            .output_len();
        self.redraw
    }

    /// An acknowledgement that starts with no redraw charge may check terminal blocking.
    pub(crate) fn acknowledge_redraw(&mut self, bytes: usize) -> bool {
        if self.redraw == 0 {
            return true;
        }
        self.redraw = self
            .redraw
            .saturating_sub(bytes);
        false
    }

    pub(crate) fn discard_control_output(&mut self) {
        self.flags
            .insert(ClientFlags::CONTROL_DISCARD);
    }

    /// Applies additions before removals so a bit in both masks is cleared.
    pub(crate) fn apply_flags(&mut self, set: ClientFlags, clear: ClientFlags) {
        self.flags
            .insert(set);
        self.flags
            .remove(clear);
    }

    pub(crate) fn forget_fd(&mut self) {
        self.fd = None;
    }

    pub(crate) fn pan(&self) -> Point {
        self.pan
    }

    pub(crate) fn set_pan(&mut self, pan: Point) {
        self.pan = pan;
    }

    pub(crate) fn enter_source_file(&mut self) -> usize {
        self.source_file_depth += 1;
        self.source_file_depth
    }

    pub(crate) fn leave_source_file(&mut self) -> usize {
        self.source_file_depth -= 1;
        self.source_file_depth
    }

    pub(crate) fn install_control_state(&mut self, state: Box<ControlState>) {
        self.control_state = Some(state);
    }

    /// Releases protocol state only after its endpoint close barrier has completed.
    pub(crate) fn take_control_state(&mut self) -> Option<Box<ControlState>> {
        self.control_state
            .take()
    }

    pub(crate) fn install_prompt(&mut self, prompt: Box<Prompt>) {
        self.prompt = Some(prompt);
    }

    pub(crate) fn overlay_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.overlay_deadline_order
    }

    pub(crate) fn install_overlay(&mut self, overlay: Box<PopupState>) {
        self.overlay = Some(overlay);
    }

    pub(crate) fn take_overlay(&mut self) -> Option<Box<PopupState>> {
        self.overlay
            .take()
    }

    pub(crate) fn click_event(&self) -> MouseEvent {
        self.click_event
    }

    /// Clicks continue only on the same button, region and pane.
    pub(crate) fn click_matches(&self, button: u32, location: MouseLocation, pane: Option<PaneId>) -> bool {
        self.click_button == button && self.click_location == Some(location) && self.click_pane == pane
    }

    pub(crate) fn record_click(
        &mut self,
        event: MouseEvent,
        location: MouseLocation,
        pane: Option<PaneId>,
    ) -> Option<DeadlineDispatchOrder> {
        self.click_event = event;
        self.click_button = event.button;
        self.click_location = Some(location);
        self.click_pane = pane;
        self.click_deadline_order
    }

    pub(crate) fn repeat_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.repeat_deadline_order
    }

    pub(crate) fn record_key_binding(&mut self, key: Key) {
        self.keys
            .record_binding(key);
    }

    pub(crate) fn detach_message(&self) -> (MessageType, &[u8]) {
        (
            self.exit_msgtype
                .expect("detach requested without a message type"),
            &self.exit_session,
        )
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
            core,
            name,
            client.flags,
            client.theme,
            &client.theme_colours,
            (&mut client.written, &mut client.discarded),
            options,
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
                .path()
                .map_or(b"".as_slice(), |path| path.as_ref());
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
            Some(build_c_string(|value| value.bytes(path)))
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
                .progress_bar();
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
                if window.latest_client() != Some(lost_key) {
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
                    if current.key() != Some(window_key) {
                        continue;
                    }
                    let candidate = registry
                        .client(key)
                        .expect("active candidate");
                    let activity = candidate.activity_time;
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

    fn dispatch_shell(core: &CoreState, key: ClientKey, process: &mut Process) {
        let mut shell = option_string(core, OptionOwner::GlobalSession, b"default-shell");
        if !checkshell(&shell) {
            shell = PATH_BSHELL
                .to_bytes()
                .into();
        }
        let shell = build_c_string(|writer| writer.bytes(&shell));
        let peer = core.with_registry(|registry| {
            registry
                .client(key)
                .expect("shell client disappeared")
                .peer_sender()
                .expect("live client is missing its peer")
        });
        let _ = peer.send(MessageType::MSG_SHELL, shell.as_bytes_with_nul(), None);
        process.kill_peer(peer.id());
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
            window.menu()?;
            let client = registry
                .client(client_key)
                .expect("menu client");
            Some((
                window
                    .key()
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
            if mouse.status_at == Some(0) {
                if mouse.y < mouse.status_lines {
                    mouse.y = u32::MAX;
                    mouse.x = mouse.y;
                } else {
                    mouse.y = (mouse.y - mouse.status_lines).wrapping_add(offset_y);
                }
            } else if mouse
                .bottom_status_row()
                .is_some_and(|row| mouse.y >= row)
            {
                mouse.y = u32::MAX;
                mouse.x = mouse.y;
            } else {
                mouse.y = mouse
                    .y
                    .wrapping_add(offset_y);
            }
        }
        if menu_key(core, client_key, window_key, &new_event) {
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
                    .key()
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
    stdin: Option<Descriptor<OwnedFd>>,
    stdout: Option<Descriptor<OwnedFd>>,
}

impl IdentifiedDescriptors {
    pub(crate) fn take_stdin(&mut self) -> Option<Descriptor<OwnedFd>> {
        self.stdin
            .take()
    }

    pub(crate) fn take_stdout(&mut self) -> Option<Descriptor<OwnedFd>> {
        self.stdout
            .take()
    }

    /// Replacement drops the displaced descriptor, including when identification clears the slot.
    pub(crate) fn replace_stdin(&mut self, descriptor: Option<Descriptor<OwnedFd>>) {
        self.stdin = descriptor;
    }

    pub(crate) fn replace_stdout(&mut self, descriptor: Option<Descriptor<OwnedFd>>) {
        self.stdout = descriptor;
    }
}

pub use crate::config::key_string::Key;
use crate::config::key_string::KeyModifiers;
use crate::config::key_string::{KeyType, MouseLocation};
use crate::platform::PATH_BSHELL;

#[path = "appearance.rs"]
mod appearance;
#[path = "client_keys.rs"]
mod client_keys;
#[path = "client_paste.rs"]
mod client_paste;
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

use appearance::*;
use client_keys::*;
use client_paste::*;
use commands::*;
pub use flags::*;
use identify::*;
pub(crate) use keys::*;
pub(crate) use lifecycle::*;
pub(crate) use messages::*;
use mouse::*;
use notifications::*;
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

    /// Retains client storage through a reentrant or deferred operation.
    pub(crate) fn retain(&self) {
        self.core
            .with_registry_mut(|registry| registry.pin_client(self.key))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin client"));
    }

    /// Releases a storage pin and queues reclamation only when the final owner has gone.
    pub(crate) fn release(&self) {
        let remaining = self
            .core
            .with_registry_mut(|registry| {
                let references = registry
                    .client_pins(self.key)
                    .expect("client model registration missing");
                let client = registry
                    .client(self.key)
                    .expect("retained client disappeared");
                crate::log_debug!("unref client {client:p} ({references} references)");
                registry.unpin_client(self.key)
            })
            .unwrap_or_else(|_| crate::fatalx!("failed to unpin client"));
        if remaining == 0 {
            self.core
                .defer_free(DeferredFree::Client(self.key));
        }
    }

    /// Opens this client's terminal while retaining tmux's raw-byte failure text.
    pub(crate) fn open(&self) -> crate::error::Result<()> {
        let (flags, tty_name) = self.read(|client| (client.flags(), BString::from(client.tty_name())));
        if flags.intersects(ClientFlags::CONTROL) {
            return Ok(());
        }
        let mut is_server_terminal = tty_name.as_slice() == crate::platform::PATH_TTY.to_bytes();
        if !is_server_terminal {
            let (stdin, stdout, stderr) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
            for descriptor in [stdin.as_fd(), stdout.as_fd(), stderr.as_fd()] {
                if !std::io::IsTerminal::is_terminal(&descriptor) {
                    continue;
                }
                if let Ok(name) = rustix::termios::ttyname(descriptor, Vec::new())
                    && tty_name.as_slice() == name.as_bytes()
                {
                    is_server_terminal = true;
                    break;
                }
            }
        }
        if is_server_terminal {
            return Err(ClientError::ConnectionTerminalInUse {
                name: tty_name,
            }
            .into());
        }
        if !flags.contains(ClientFlags::TERMINAL) {
            return Err(ClientError::ConnectionTerminalRequired.into());
        }
        TtyClient::new(self.core, self.key).open()
    }

    /// Starts client loss, waiting for an open terminal's close barrier before final teardown.
    pub(crate) fn lost(&self) {
        let terminal_is_open = self.update(|client| {
            let open = client
                .flags()
                .contains(ClientFlags::TERMINAL)
                && !client
                    .tty()
                    .native()
                    .is_closed();
            if open {
                client.mark_dead();
            }
            open
        });
        if terminal_is_open {
            TtyClient::new(self.core, self.key).free();
            return;
        }
        self.finish_loss();
    }

    /// Tears down a lost client's resources once, releasing its owner pin at the proper close barrier.
    pub(super) fn finish_loss(&self) {
        let core = self.core;
        let key = self.key;
        let started = self.update(|client| {
            if client.teardown_started {
                return false;
            }
            client.teardown_started = true;
            client.mark_dead();
            true
        });
        if !started {
            return;
        }
        if core.cfg_client() == Some(key) {
            core.set_cfg_client(None);
        }
        core.remove_deadline_owner(DeadlineOwner::Client(key));
        self.clear_overlay();
        core.status_line()
            .clear_prompt(key);
        self.update(Client::clear_status_message);
        let files = ClientFiles::new(core);
        for file in files.keys(FileScope::Client(key)) {
            files.fire_done(file, Err(std::io::Error::from(rustix::io::Errno::INTR)));
        }
        assert!(
            core.with_registry_mut(|registry| registry.detach_client(key)),
            "lost client missing from active order"
        );
        let attached = self.read(|client| {
            crate::log_debug!("lost client {client:p}");
            client
                .flags()
                .contains(ClientFlags::ATTACHED)
        });
        if attached {
            Client::attached_lost(core, key);
            Events::new(core).fire(Notification::ClientDetached(NotificationData::for_client(core, key)));
        }
        let notify_closed = self.read(|client| {
            client
                .assigned_name()
                .is_some()
                && client
                    .flags()
                    .intersects(ClientFlags::CONTROL | ClientFlags::TERMINAL)
        });
        if notify_closed {
            Events::new(core).fire(Notification::ClientClosed(NotificationData::for_client(core, key)));
        }
        if self.read(|client| {
            client
                .flags()
                .contains(ClientFlags::CONTROL)
        }) {
            core.control_clients()
                .context(key)
                .stop();
        }
        if self.read(|client| {
            client
                .flags()
                .contains(ClientFlags::TERMINAL)
        }) {
            TtyClient::new(core, key).free();
        }
        self.update(|client| {
            client.ttyname = None;
            client
                .clipboard_panes
                .clear();
            client.term_name = None;
            client.term_type = None;
            client
                .term_caps
                .clear();
            client
                .status_line_mut()
                .clear();
        });
        input_cancel_requests(core, key);
        self.update(|client| {
            client.title = None;
            client.path = None;
            client.cwd = None;
            client
                .exit_session
                .clear();
            client.exit_message = None;
            client.clear_key_table();
            client.clear_message();
        });
        format_lost_client(core, key);
        let peer = self.update(|client| {
            client.environ = Environment::default();
            client
                .peer
                .take()
                .expect("live client is missing its peer")
        });
        // The driver retires the socket at its next re-entry boundary after the sender is removed.
        peer.close();
        // Identified control clients release the owner pin at the endpoint barrier, incomplete ones here.
        let has_barrier = self.update(|client| {
            if client
                .control_state()
                .is_some()
            {
                return true;
            }
            client
                .identified()
                .stdin = None;
            client
                .identified()
                .stdout = None;
            false
        });
        if !has_barrier {
            self.release();
        }
        WindowResizes::new(core).recalculate_all(false);
        ServerActions::new(core).check_unattached();
        crate::app::server_socket::ServerSocket::new(core).update();
    }

    /// Releases the active-list owner's pin after the control endpoint and terminal fences have joined.
    pub(crate) fn control_closed(&self) {
        self.update(|client| {
            assert!(
                client
                    .flags()
                    .contains(ClientFlags::CONTROL)
            );
            assert!(client.teardown_started);
            assert!(
                client
                    .control_state()
                    .is_none()
            );
            assert!(
                client
                    .identified()
                    .stdin
                    .is_none()
            );
            assert!(
                client
                    .identified()
                    .stdout
                    .is_none()
            );
        });
        self.release();
    }

    /// Reclaims unpinned client storage only at the driver's deferred-free boundary.
    pub(crate) fn free_deferred(&self) {
        let redraw_scene = self
            .core
            .with_registry_mut(|registry| {
                let references = registry
                    .client_pins(self.key)
                    .expect("client model registration missing");
                let client = registry
                    .client_mut(self.key)
                    .expect("deferred client disappeared");
                crate::log_debug!("free client {client:p} ({references} references)");
                client.take_redraw_scene()
            });
        drop(redraw_scene);
        self.core
            .with_command_state(|state| state.remove_client_queue(self.key));
        let owner = self
            .core
            .with_registry_mut(|registry| registry.remove_client(self.key));
        if let Some(mut owner) = owner {
            owner.core_handle = None;
            owner.model_key = None;
            drop(owner);
        }
    }

    /// Commits exit only after pending control and file output drains, unless the deadline forces it.
    pub(super) fn check_exit(&self, force: bool) {
        let core = self.core;
        let key = self.key;
        let ready = core.with_registry_mut(|registry| {
            let Some(client) = registry.client_mut(key) else {
                return false;
            };
            let flags = client.flags();
            if flags.intersects(ClientFlags::DEAD | ClientFlags::EXITED) || !flags.contains(ClientFlags::EXIT) {
                return false;
            }
            if flags.contains(ClientFlags::CONTROL) {
                let state = client
                    .control_state_mut()
                    .expect("control client missing state");
                if force {
                    state.discard_all();
                } else {
                    state.discard();
                    if !state.all_done() {
                        client.start_exit_timer(core);
                        return false;
                    }
                }
            }
            true
        });
        if !ready {
            return;
        }
        if !force {
            let files = ClientFiles::new(core);
            for file in files.keys(FileScope::Client(key)) {
                if files.pending_bytes(file) != 0 {
                    self.read(|client| client.start_exit_timer(core));
                    return;
                }
            }
        }
        self.update(Client::mark_exited);
        core.disarm(DeadlineOwner::Client(key), DeadlineKind::ClientExit);
        let (peer, message_type, data) = self.read(|client| {
            client.start_exit_timer(core);
            let (message_type, data) = match client.exit_type() {
                ClientExitType::Return => {
                    let exit_message = client.exit_message();
                    let message_size = exit_message.map_or(0, |message| message.len() + 1);
                    let mut data = Vec::with_capacity(size_of::<i32>() + message_size);
                    data.extend_from_slice(
                        &client
                            .exit_status()
                            .to_ne_bytes(),
                    );
                    if let Some(exit_message) = exit_message {
                        data.extend_from_slice(exit_message);
                        data.push(0);
                    }
                    (MessageType::MSG_EXIT, data)
                }
                ClientExitType::Shutdown => (MessageType::MSG_SHUTDOWN, Vec::new()),
                ClientExitType::Detach => {
                    let (message_type, name) = client.detach_message();
                    let session_name = build_c_string(|message| message.bytes(name));
                    (message_type, session_name.into_bytes_with_nul())
                }
            };
            (client.peer_sender(), message_type, data)
        });
        if let Some(peer) = peer {
            let _ = peer.send(message_type, &data, None);
        }
    }

    /// Runs a drag handler only after releasing the client lookup borrow.
    pub(super) fn dispatch_mouse_drag(&self, mouse: &mut MouseEvent, kind: DragCallback) {
        let dispatch = self.read(|client| match kind {
            DragCallback::Update => Some(
                client
                    .tty()
                    .drag_update()
                    .expect("drag update callback missing"),
            ),
            DragCallback::Release => client
                .tty()
                .drag_release(),
        });
        if let Some(callback) = dispatch {
            callback(self.core, self.key, mouse);
        }
    }

    /// Synchronizes terminal modes from a snapshot without retaining a client borrow across output.
    pub(super) fn reset_state(&self) {
        if let Some(reset) = ResetState::capture(self.core, self.key) {
            reset.apply(self.core, self.key);
        }
    }

    /// Installs a popup after closing the previous one, then refreshes focus and redraw state.
    pub(crate) fn set_overlay(&self, delay: u32, overlay: Box<PopupState>) {
        let core = self.core;
        let key = self.key;
        let owner = DeadlineOwner::Client(key);
        self.clear_overlay();
        core.disarm(owner, DeadlineKind::ClientOverlay);
        if delay != 0 {
            let order = self.read(|client| {
                client
                    .overlay_deadline_order()
                    .expect("client missing overlay deadline order")
            });
            core.arm(
                owner,
                DeadlineKind::ClientOverlay,
                order,
                Instant::now() + Duration::from_millis(u64::from(delay)),
            );
        }
        let window = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(key)
                .expect("overlay client disappeared");
            client.install_overlay(overlay);
            registry
                .client_current_window(key)
                .and_then(|window| window.key())
        });
        core.windows()
            .update_focus(window);
        self.update(Client::request_redraw);
    }

    /// Removes and closes the overlay outside registry storage before unfreezing the terminal.
    pub(crate) fn clear_overlay(&self) {
        let core = self.core;
        let key = self.key;
        let has_overlay = core.with_registry(|registry| {
            registry
                .client(key)
                .is_some_and(Client::has_overlay)
        });
        if !has_overlay {
            return;
        }
        core.disarm(DeadlineOwner::Client(key), DeadlineKind::ClientOverlay);
        let overlay = self.update(|client| {
            client
                .take_overlay()
                .expect("client overlay disappeared while clearing")
        });
        overlay.close(core);
        let window = core.with_registry_mut(|registry| {
            let client = registry
                .client_mut(key)
                .expect("overlay client disappeared");
            client
                .tty_mut()
                .remove_flags(TtyFlags::FREEZE | TtyFlags::NO_CURSOR);
            registry
                .client_current_window(key)
                .and_then(|window| window.key())
        });
        core.windows()
            .update_focus(window);
        self.update(Client::request_redraw);
    }

    /// Applies terminal reports by stable identity; focus notifications may remove the client.
    pub(crate) fn update_from_tty(&self, update: TtyClientUpdate) {
        let core = self.core;
        let key = self.key;
        if !core.with_registry(|registry| {
            registry
                .client(key)
                .is_some()
        }) {
            return;
        }
        match update {
            TtyClientUpdate::ThemeColours => self.update_theme_colours(),
            TtyClientUpdate::SessionTheme => {
                let session = self.read(Client::session_key);
                if let Some(session) = session {
                    core.sessions()
                        .theme_changed(session);
                }
            }
            TtyClientUpdate::FocusIn => {
                self.update(|client| client.set_focused(true));
                core.events()
                    .fire(Notification::ClientFocusIn(self.notification()));
                let window = core.with_registry(|registry| {
                    registry
                        .client_current_window(key)
                        .and_then(|window| window.key())
                });
                core.windows()
                    .update_focus(window);
            }
            TtyClientUpdate::FocusOut => {
                let window = core.with_registry_mut(|registry| {
                    let client = registry
                        .client_mut(key)
                        .expect("focus client disappeared");
                    client.set_focused(false);
                    registry
                        .client_current_window(key)
                        .and_then(|window| window.key())
                });
                core.windows()
                    .update_focus(window);
                core.events()
                    .fire(Notification::ClientFocusOut(self.notification()));
            }
        }
    }

    /// Sends the detach command with the session's shell, preserving the two NUL-terminated wire strings.
    pub(crate) fn exec(&self, command: &[u8]) {
        let core = self.core;
        let command = c_string_bytes(command);
        if command.is_empty() {
            return;
        }
        let Some((session, peer)) = core.with_registry(|registry| {
            let client = registry.client(self.key)?;
            Some((client.session_key(), client.peer_sender()))
        }) else {
            return;
        };
        let owner = session.map_or(OptionOwner::GlobalSession, OptionOwner::Session);
        let mut shell = option_string(core, owner, b"default-shell");
        if !checkshell(&shell) {
            shell = BString::from(PATH_BSHELL.to_bytes());
        }
        let mut message = Vec::with_capacity(command.len() + shell.len() + 2);
        message.extend_from_slice(command);
        message.push(0);
        message.extend_from_slice(&shell);
        message.push(0);
        if let Some(peer) = peer {
            let _ = peer.send(MessageType::MSG_EXEC, &message, None);
        }
    }

    /// Resolves theme formats without keeping client storage borrowed across expansion.
    pub(crate) fn update_theme_colours(&self) {
        let core = self.core;
        let key = self.key;
        let option = option_number(core, OptionOwner::Global, b"theme");
        if option == 1 {
            self.update(|client| {
                for colour in ThemeColour::ALL {
                    client.theme_colours[colour.index()] = Colour::Basic(colour.terminal_colour());
                }
            });
            return;
        }
        let mut tree = FormatTree::new_no_jobs(core, Some(key), None, FormatTag::None, FormatFlags::NO_JOBS);
        tree.defaults(Some(key), None, None, None);
        let (mut theme, background) = self.read(|client| {
            (
                client.theme,
                client
                    .tty()
                    .reported_colours()
                    .1,
            )
        });
        if theme == ClientTheme::THEME_UNKNOWN {
            theme = background.map_or(ClientTheme::THEME_UNKNOWN, Colour::background_theme);
        }
        if option == 2 {
            theme = ClientTheme::THEME_LIGHT;
        } else if option == 3 {
            theme = ClientTheme::THEME_DARK;
        }
        for colour in ThemeColour::ALL {
            self.update(|client| client.theme_colours[colour.index()] = Colour::Default);
            let option_name = colour
                .option_name(theme)
                .to_bytes();
            let value = option_string(core, OptionOwner::Global, option_name);
            let expanded = tree.expand(&value);
            // A theme colour cannot be defined as another theme colour.
            if let Ok(value) = Colour::try_from(expanded.as_slice())
                && !matches!(value, Colour::Theme(_))
            {
                self.update(|client| client.theme_colours[colour.index()] = value);
            }
        }
    }

    /// Resolves the session's default byte name; unattached clients and empty names use root.
    pub(super) fn default_key_table(&self) -> BString {
        let Some(session) = self.read(Client::session_key) else {
            return BString::from("root");
        };
        let name = option_string(self.core, OptionOwner::Session(session), b"key-table");
        if name.is_empty() { BString::from("root") } else { name }
    }

    /// Queues a command failure before requesting this client's exit.
    pub(super) fn queue_command_error(&self, error: crate::error::Error) {
        self.core
            .command_queues()
            .append(Some(self.key), cmdq_get_error(error));
        self.update(Client::request_exit);
    }

    /// Selects a named key table or resolves this client's session default before committing it.
    pub(crate) fn set_key_table(&self, name: Option<&[u8]>) {
        let name = match name {
            Some(name) => BString::from(name),
            None => self.default_key_table(),
        };
        let table = ClientKeys::activate_table(self.core, &name);
        self.update(|client| client.set_key_table(table));
    }

    /// Captures the client's resolved target and byte-preserving public notification fields.
    pub(super) fn notification(&self) -> Box<NotificationData> {
        let core = self.core;
        let mut target = FindState::default();
        let mut event = NotificationData::new();
        target.fill_from_client(core, Some(self.key), FindFlags::empty());
        event.set_target_keys(core, &target);
        event.set_client_key(core, b"client", self.key);
        if let Some(session) = target.session_key() {
            event.set_session_key(core, b"session", session);
        }
        if let Some(window) = target.window_key() {
            event.set_window_key(core, b"window", window);
        }
        let index = core.with_registry(|registry| {
            let winlink = registry.winlink(target.winlink_key()?)?;
            Some(winlink.index())
        });
        if let Some(index) = index.or(target.index()) {
            event.set_int(b"window_index", index);
        }
        if let Some(pane) = target.pane_key() {
            event.set_pane_key(core, b"pane", pane);
        }
        event
    }

    /// Publishes old and new terminal sizes after releasing the client borrow.
    pub(super) fn fire_resized(&self, old_width: u32, old_height: u32) {
        let mut event = self.notification();
        let size = self.read(|client| {
            client
                .tty()
                .size()
        });
        event.set_uint(b"width", size.width);
        event.set_uint(b"height", size.height);
        event.set_uint(b"old_width", old_width);
        event.set_uint(b"old_height", old_height);
        self.core
            .events()
            .fire(Notification::ClientResized(event));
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
                        pane.tty() == client.tty_name()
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
                .and_then(|session| session.key());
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
            core.windows()
                .update_focus(previous_window);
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
                    .set_latest_client(Some(key));
                window
            });
            WindowResizes::new(core).recalculate_all(false);
            core.windows()
                .update_focus(Some(window));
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
                    .clear_alerts();
            });
            Alerts::new(core).check_session(session);
            TtyViewport::update_client(core, key);
            core.status_line()
                .start_timer(key);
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
    pub(crate) fn send(&self, message_type: MessageType, payload: &[u8]) -> Result<(), ClientSendFailed> {
        let peer = self
            .read(Client::peer_sender)
            .ok_or(ClientSendFailed)?;
        peer.send(message_type, payload, None)
            .map_err(|_| ClientSendFailed)
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// Delivers a NUL-terminated environment entry the way an identifying client sends it.
    pub(crate) fn identify_environment(
        driver: &mut crate::app::driver::RoleDriver,
        key: ClientKey,
        entry: &[u8],
    ) {
        let mut message = PeerMessage::from_parts(
            crate::ipc::owned::PeerMessageHeader {
                message_type: u32::from(MessageType::MSG_IDENTIFY_ENVIRON),
                encoded_len: (crate::ipc::codec::WIRE_HEADER_LEN + entry.len()) as u32,
                peer_id: 0,
                process_id: 0,
            },
            entry.to_vec(),
            None,
        );
        let mut io = driver.io_context();
        ClientIdentify::new(io.core(), key)
            .dispatch(MessageType::MSG_IDENTIFY_ENVIRON, &mut message, &mut io)
            .unwrap();
    }

    /// Registers a named client whose terminal and owner share the same stable identity.
    pub(crate) fn register_test_client(core: &CoreState, name: &[u8]) -> ClientKey {
        register_test_client_with_flags(core, name, ClientFlags::empty())
    }

    /// Registers a named client with caller-selected initial flags and no session.
    pub(crate) fn register_test_client_with_flags(
        core: &CoreState,
        name: &[u8],
        flags: ClientFlags,
    ) -> ClientKey {
        register_test_client_with_flags_and_session(core, name, flags, None)
    }

    /// Registers a named client attached to an existing session without attachment side effects.
    pub(crate) fn register_test_client_with_session(
        core: &CoreState,
        name: &[u8],
        session: SessionKey,
    ) -> ClientKey {
        register_test_client_with_flags_and_session(core, name, ClientFlags::empty(), Some(session))
    }

    /// Registers a client with explicit flags and attachment, preserving byte names and TTY identity.
    pub(crate) fn register_test_client_with_flags_and_session(
        core: &CoreState,
        name: &[u8],
        flags: ClientFlags,
        session: Option<SessionKey>,
    ) -> ClientKey {
        let mut owner = Box::new(Client::empty());
        owner.identify_name(Some(BString::from(name)));
        owner.apply_flags(flags, ClientFlags::empty());
        let key = core.with_registry_mut(|registry| {
            owner.set_session(session.map(|key| {
                registry
                    .session(key)
                    .expect("fixture session is registered")
            }));
            registry.insert_client(owner)
        });
        core.with_registry_mut(|registry| {
            registry
                .client_mut(key)
                .unwrap()
                .set_registry_identity(core.handle(), key);
        });
        key
    }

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
    use test_support::register_test_client;

    mod peer_send {
        use super::*;

        /// Given a registered client without a peer, when a frame is sent, then sending fails.
        #[test]
        fn missing_peer_refused() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = register_test_client(&core, b"no-peer");

            // When / Then
            assert!(
                ClientView::new(&core, client)
                    .send(MessageType::MSG_READY, &[])
                    .is_err()
            );
        }
    }

    mod registration {
        use super::*;

        /// Given raw names and selected flags/session, when registered, then only those values are committed.
        #[test]
        fn fixtures_preserve_empty_and_raw_names_without_attachment_effects() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"fixture-session");
            let flags = ClientFlags::CONTROL | ClientFlags::READ_ONLY;
            for name in [b"".as_slice(), b"client-\xff"] {
                for session in [None, Some(session)] {
                    // When
                    let key =
                        test_support::register_test_client_with_flags_and_session(&core, name, flags, session);

                    // Then
                    core.with_registry(|registry| {
                        let client = registry
                            .client(key)
                            .unwrap();
                        assert_eq!(client.name(), name, "name changed during registration");
                        assert_eq!(client.flags(), flags, "registration added attachment flags");
                        assert_eq!(client.session_key(), session, "attachment changed");
                        assert_eq!(client.last_session_key(), None, "registration invented history");
                    });
                }
            }
        }
    }

    mod attachment_behaviour {
        use super::*;

        /// Given an attached client, when switching, reattaching and detaching, then history follows tmux order.
        #[test]
        fn switches_record_the_previous_session_and_detach_clears_history() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let first = test_support::session(&core, b"first");
            let second = test_support::session(&core, b"second");
            let mut client = Client::empty();

            // When / Then
            client.commit_attachment(None, Some(first));
            assert_eq!(client.session_key(), Some(first), "initial attachment missing");
            assert_eq!(client.last_session_key(), None, "initial attachment invented history");
            client.commit_attachment(Some(first), Some(second));
            assert_eq!(client.last_session_key(), Some(first), "switch lost the previous session");
            client.commit_attachment(Some(second), Some(second));
            assert_eq!(client.last_session_key(), Some(first), "reattach overwrote history");
            client.commit_attachment(Some(second), None);
            assert_eq!(client.session_key(), None, "detach kept an attachment");
            assert_eq!(client.last_session_key(), None, "detach kept history");
            assert!(
                client
                    .flags
                    .contains(ClientFlags::FOCUSED),
                "attachment did not restore focus"
            );
        }

        /// Given only detached clients, when counted, then there are no live attachments.
        #[test]
        fn detached_clients_do_not_count() {
            // Given
            let core = crate::app::core::test_support::test_core();
            crate::control::test_support::queued_client(&core);
            // When / Then
            assert_eq!(ServerActions::new(&core).attached_client_count(), 0, "detached client contributed");
        }

        /// Given attached, unattached and stale sessions, when counted, then only a live attachment contributes.
        #[test]
        fn unattached_and_stale_sessions_do_not_count() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"count");
            let attached = crate::control::test_support::queued_client(&core);
            let unattached = crate::control::test_support::queued_client(&core);
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(attached)
                    .unwrap()
                    .session = Some(session);
                let client = registry
                    .client_mut(unattached)
                    .unwrap();
                client.session = Some(session);
                client
                    .flags
                    .insert(ClientFlags::UNATTACHED);
            });

            // When / Then
            assert_eq!(ServerActions::new(&core).attached_client_count(), 1, "unattached client contributed");
            core.with_registry_mut(|registry| registry.remove_session(session))
                .unwrap();
            assert_eq!(ServerActions::new(&core).attached_client_count(), 0, "stale session contributed");
        }
    }

    mod overlay_drawing {
        use super::*;

        /// Given a client without an overlay, when drawn or cleared, then its redraw flags stay unchanged.
        #[test]
        fn absent_overlay_does_not_request_redraw() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = crate::control::test_support::queued_client(&core);
            // When
            PopupState::draw(&core, key);
            ClientView::new(&core, key).clear_overlay();
            // Then
            let flags = ClientView::new(&core, key).read(Client::flags);
            assert_eq!(flags, ClientFlags::empty());
        }
    }

    mod identified_descriptors {
        use super::*;
        use std::io::Read;
        use std::os::unix::net::UnixStream;

        /// Given a borrowed terminal descriptor, when forgotten, then the resource owner still keeps it open.
        #[test]
        fn forgetting_the_terminal_descriptor_does_not_close_its_owner() {
            // Given
            let (terminal, mut peer) = UnixStream::pair().unwrap();
            peer.set_nonblocking(true)
                .unwrap();
            let mut client = Client::empty();
            client.fd = Some(terminal.as_raw_fd());
            assert_eq!(client.fd(), Some(terminal.as_raw_fd()));
            // When
            client.forget_fd();
            // Then
            assert_eq!(client.fd(), None);
            assert_eq!(
                peer.read(&mut [0])
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::WouldBlock
            );
            drop(terminal);
            assert_eq!(
                peer.read(&mut [0])
                    .unwrap(),
                0
            );
        }

        /// Given identified descriptors, when replaced or handed off, then only the owning slot closes them.
        #[test]
        fn replacement_closes_the_old_descriptor_and_handoff_keeps_the_new_one_alive() {
            // Given
            let mut identified = IdentifiedDescriptors::default();
            for slot in [&mut identified.stdin, &mut identified.stdout] {
                let (old, mut old_peer) = UnixStream::pair().unwrap();
                let (new, mut new_peer) = UnixStream::pair().unwrap();
                new_peer
                    .set_nonblocking(true)
                    .unwrap();
                *slot = Some(Descriptor::owned(old.into()));
                // When
                *slot = Some(Descriptor::owned(new.into()));
                // Then
                assert_eq!(
                    old_peer
                        .read(&mut [0])
                        .unwrap(),
                    0,
                    "replacement did not close the old descriptor"
                );
                // When
                let handed_off = slot
                    .take()
                    .unwrap();
                // Then
                assert!(slot.is_none(), "handoff retained slot ownership");
                assert_eq!(
                    new_peer
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    std::io::ErrorKind::WouldBlock
                );
                drop(handed_off);
                assert_eq!(
                    new_peer
                        .read(&mut [0])
                        .unwrap(),
                    0,
                    "handed-off owner did not close the descriptor"
                );
            }
        }

        /// Given a client that dies before identify completes, when dropped, then both pending descriptors close.
        #[test]
        fn dropping_a_client_closes_both_pending_descriptors() {
            // Given
            let mut client = Client::empty();
            let (stdin, mut stdin_peer) = UnixStream::pair().unwrap();
            let (stdout, mut stdout_peer) = UnixStream::pair().unwrap();
            client
                .identified
                .stdin = Some(Descriptor::owned(stdin.into()));
            client
                .identified
                .stdout = Some(Descriptor::owned(stdout.into()));
            // When
            drop(client);
            // Then
            assert_eq!(
                stdin_peer
                    .read(&mut [0])
                    .unwrap(),
                0,
                "client retained stdin"
            );
            assert_eq!(
                stdout_peer
                    .read(&mut [0])
                    .unwrap(),
                0,
                "client retained stdout"
            );
        }
    }

    mod key_activity {
        use super::*;

        /// Given an attached read-only client, when a mouse key drains, then activity advances before rejection.
        #[test]
        fn read_only_mouse_updates_activity_and_preserves_the_previous_time() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let session = test_support::session(&core, b"activity");
            let key = test_support::register_test_client_with_flags_and_session(
                &core,
                b"activity",
                ClientFlags::READ_ONLY,
                Some(session),
            );
            let previous = Timestamp::new(123, 456_000).unwrap();
            ClientView::new(&core, key).update(|client| client.touch_activity(previous));
            let event = KeyEvent {
                key: Key::MOUSE,
                ..KeyEvent::default()
            };
            server_client_handle_key(&core, key, event, None).unwrap();

            // When
            assert_eq!(crate::command::cmd_queue::cmdq_next(Some(key), &mut driver.io_context()), 1);

            // Then
            ClientView::new(&core, key).read(|client| {
                assert_eq!(
                    client
                        .last_activity_time
                        .as_second(),
                    previous.as_second(),
                    "previous seconds changed"
                );
                assert_eq!(
                    client
                        .last_activity_time
                        .subsec_microsecond(),
                    previous.subsec_microsecond(),
                    "previous microseconds changed"
                );
                assert!(
                    client
                        .activity_time()
                        .as_second()
                        > previous.as_second(),
                    "activity did not advance"
                );
                assert!(
                    (0..1_000_000).contains(
                        &client
                            .activity_time()
                            .subsec_microsecond()
                    ),
                    "activity is not in microseconds"
                );
            });
        }
    }

    mod nesting {
        use super::*;
        use crate::app::server_client::test_support::identify_environment;

        /// Given a raw-byte tty shared with a pane, when nesting is checked, then only indexed panes count.
        #[test]
        fn a_matching_indexed_pane_requires_nonempty_tmux() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let key = crate::control::test_support::queued_client(&core);
            let client = ClientView::new(&core, key);
            client.update(|client| client.ttyname = Some(BString::from(b"/dev/pts/\xff")));
            let pane = crate::mux::window::test_support::pane(&core, crate::geometry::Size::default());
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane)
                    .unwrap()
                    .set_tty(BString::from(b"/dev/pts/\xff"));
            });

            // When / Then
            assert!(!client.is_nested(), "matching tty without TMUX was nested");
            identify_environment(&mut driver, key, b"TMUX=socket,42,0\0");
            assert!(client.is_nested(), "matching raw tty was not nested");
            identify_environment(&mut driver, key, b"TMUX=\0");
            assert!(!client.is_nested(), "empty TMUX was nested");
            identify_environment(&mut driver, key, b"TMUX=socket,42,0\0");
            core.with_registry_mut(|registry| registry.detach_pane_index(pane));
            assert!(!client.is_nested(), "detached pane storage was nested");
        }

        /// Given missing, cleared, empty and nonempty TMUX values without a matching pane, then none is nested.
        #[test]
        fn environment_alone_does_not_imply_a_nested_client() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let owner = crate::app::core::test_support::test_core();
            let core = owner.shared_state();
            let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
            let key = crate::control::test_support::queued_client(&core);
            let client = ClientView::new(&core, key);
            client.update(|client| client.ttyname = Some(BString::from(b"/dev/pts/\xff")));

            // When / Then
            assert!(!client.is_nested(), "missing TMUX was nested");
            // Identify cannot transmit a cleared entry; this is the owning type's environment invariant.
            client.update(|client| {
                client
                    .environ
                    .clear(b"TMUX")
            });
            assert!(!client.is_nested(), "cleared TMUX was nested");
            for entry in [b"TMUX=\0".as_slice(), b"TMUX=socket,42,0\0"] {
                identify_environment(&mut driver, key, entry);
                assert!(!client.is_nested(), "TMUX {entry:?} was nested without a pane");
            }
        }
    }

    mod terminal_features {
        use super::*;

        /// Given enabled and disabled feature masks, when resolving effective features, then exclusions win without changing either mask.
        #[test]
        fn disabled_features_are_excluded_without_mutating_the_masks() {
            // Given
            for (enabled, disabled, expected) in [(0, 0, 0), (0b1011, 0b1010, 1), (0b11, 0b100, 0b11)] {
                let mut client = Client::empty();
                client.term_features = TerminalFeatures::from_bits_retain(enabled);
                client.term_nofeatures = TerminalFeatures::from_bits_retain(disabled);

                // When
                let effective = client.effective_features();

                // Then
                assert_eq!(effective.bits(), expected, "enabled {enabled:b}, disabled {disabled:b}");
                assert_eq!(
                    client
                        .term_features
                        .bits(),
                    enabled,
                    "enabled mask changed"
                );
                assert_eq!(
                    client
                        .term_nofeatures
                        .bits(),
                    disabled,
                    "disabled mask changed"
                );
            }
        }
    }

    mod flag_updates {
        use super::*;

        /// Given unrelated and unknown client bits, when setting and clearing flags, then only the selected bits change.
        #[test]
        fn selected_flags_change_without_losing_unrelated_or_unknown_bits() {
            // Given
            let retained = ClientFlags::from_bits_retain(1 << 63) | ClientFlags::ATTACHED;
            let mut client = Client::empty();
            client.flags = retained | ClientFlags::READ_ONLY | ClientFlags::IGNORE_SIZE;

            // When
            client.apply_flags(ClientFlags::UTF8, ClientFlags::READ_ONLY | ClientFlags::IGNORE_SIZE);

            // Then
            assert_eq!(client.flags, retained | ClientFlags::UTF8, "unselected bits changed");
        }

        /// Given overlapping set and clear masks, when applying them in order, then clearing wins.
        #[test]
        fn clearing_wins_when_the_masks_overlap() {
            // Given
            let mut client = Client::empty();
            client.flags = ClientFlags::ATTACHED;

            // When
            client.apply_flags(ClientFlags::READ_ONLY | ClientFlags::IGNORE_SIZE, ClientFlags::READ_ONLY);

            // Then
            assert_eq!(client.flags, ClientFlags::ATTACHED | ClientFlags::IGNORE_SIZE, "clear lost precedence");
        }
    }

    mod redraw_requests {
        use super::*;

        /// Given an attached client, when selected redraw parts include scrollbars and status-force, then existing state remains intact.
        #[test]
        fn selected_redraw_parts_preserve_existing_state() {
            // Given
            let parts = ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE;
            let mut client = Client::empty();
            client.flags = ClientFlags::ATTACHED | ClientFlags::READ_ONLY;

            // When
            client.request_redraw_of(parts);

            // Then
            assert_eq!(
                client.flags,
                ClientFlags::ATTACHED | ClientFlags::READ_ONLY | parts,
                "state bits changed"
            );
        }

        /// Given a non-redraw state bit, when requesting redraw, then debug builds reject it before changing flags.
        #[test]
        fn non_redraw_flags_are_rejected_by_the_debug_assertion() {
            // Given
            let mut client = Client::empty();
            client.flags = ClientFlags::ATTACHED;

            // When
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                client.request_redraw_of(ClientFlags::EXIT);
            }));

            // Then
            assert_eq!(result.is_err(), cfg!(debug_assertions), "redraw mask assertion differs from build mode");
            if cfg!(debug_assertions) {
                assert_eq!(client.flags, ClientFlags::ATTACHED, "rejected flags changed state");
            }
        }
    }

    mod exit_requests {
        use super::*;

        /// Given an attached client with a message and return status, when messages request exit, then EXIT is set and bytes are replaced but status and exit kind remain.
        #[test]
        fn exit_message_preserves_bytes_status_and_exit_kind() {
            // Given
            let mut client = Client::empty();
            client.flags = ClientFlags::ATTACHED;
            client.retval = 7;
            client.exit_type = ClientExitType::Detach;
            client.exit_message = Some(BString::from(b"previous"));

            for message in [b"denied-\xff".as_slice(), b""] {
                // When
                client.exit_with_message(BString::from(message));

                // Then
                assert_eq!(
                    client
                        .exit_message
                        .as_ref()
                        .map(|message| message.as_slice()),
                    Some(message),
                    "exit message changed"
                );
                assert_eq!(client.retval, 7, "exit status changed");
                assert_eq!(client.exit_type, ClientExitType::Detach, "exit kind changed");
                assert_eq!(client.flags, ClientFlags::ATTACHED | ClientFlags::EXIT, "state bits changed");
            }
        }
    }

    mod source_file_nesting {
        use super::*;

        /// Given an existing source-file nesting depth, when nested files enter and leave, then each operation changes the depth by exactly one.
        #[test]
        fn balanced_entries_restore_the_previous_depth() {
            // Given
            let mut client = Client::empty();
            client.source_file_depth = 2;

            // When / Then
            assert_eq!(client.enter_source_file(), 3, "first entry depth");
            assert_eq!(client.enter_source_file(), 4, "nested entry depth");
            assert_eq!(client.leave_source_file(), 3, "nested completion depth");
            assert_eq!(client.leave_source_file(), 2, "previous depth was not restored");
            assert_eq!(client.source_file_depth, 2, "stored depth differs from completion depth");
        }
    }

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
            let _core = crate::app::core::test_support::test_core();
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
            let core = crate::app::core::test_support::test_core();
            let key = register_test_client(&core, b"keys");
            let client = ClientView::new(&core, key);
            client.set_key_table(Some(b"custom-\xff"));
            let previous = client
                .read(Client::key_table_ref)
                .expect("custom table missing");
            // When
            client.set_key_table(None);
            // Then
            let current = client
                .read(Client::key_table_ref)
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
            assert_eq!(
                current
                    .table()
                    .name(),
                client
                    .default_key_table()
                    .as_slice(),
                "root was not the default"
            );
        }

        /// Given a session's byte-named default, when resetting the client table, then its configured name is used.
        #[test]
        fn session_default_preserves_non_utf8_bytes_and_empty_means_root() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"keys");
            core.global_session_options()
                .borrow_mut()
                .set_default(&core, crate::config::options::OptionDef::find(b"key-table").unwrap());
            let key = test_support::register_test_client_with_session(&core, b"keys", session);
            let client = ClientView::new(&core, key);
            for (name, expected) in [(b"default-\xff".as_slice(), b"default-\xff".as_slice()), (b"", b"root")] {
                core.global_session_options()
                    .borrow_mut()
                    .set_string(b"key-table", name, false);
                // When
                client.set_key_table(None);
                // Then
                let table = client
                    .read(Client::key_table_ref)
                    .unwrap();
                assert_eq!(
                    table
                        .table()
                        .name(),
                    expected,
                    "default name {name:?}"
                );
            }
        }
    }

    mod repeat_timing {
        use super::*;

        /// Given repeatable and ordinary bindings, when timing first, changed and repeated keys, then only eligible keys repeat.
        #[test]
        fn initial_delay_applies_only_to_a_new_repeat_sequence() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"repeat");
            for name in [b"repeat-time".as_slice(), b"initial-repeat-time"] {
                core.global_session_options()
                    .borrow_mut()
                    .set_default(&core, crate::config::options::OptionDef::find(name).unwrap());
            }
            let key = Key::from_char('r');
            let mut client = Client::empty();
            client.session = Some(session);
            let cases = [
                (false, false, key, 500, 900, 0),
                (true, false, key, 0, 900, 0),
                (true, false, key, 500, 900, 900),
                (true, true, Key::from_char('x'), 500, 900, 900),
                (true, true, key, 500, 900, 500),
                (true, false, key, 500, 0, 500),
            ];
            for (repeatable, repeating, last_key, repeat, initial, expected) in cases {
                {
                    let mut options = core
                        .global_session_options()
                        .borrow_mut();
                    options.set_number(b"repeat-time", repeat);
                    options.set_number(b"initial-repeat-time", initial);
                }
                core.key_bindings()
                    .add(
                        core.utf8(),
                        b"timing",
                        key,
                        None,
                        repeatable,
                        Some(Rc::new(crate::command::cmd::CmdList::new(&core))),
                    );
                let table = KeyTableRef::lookup(&core, b"timing", false).unwrap();
                let binding = table
                    .table()
                    .binding_cloned(key)
                    .unwrap();
                client
                    .flags
                    .set(ClientFlags::REPEAT, repeating);
                client
                    .keys
                    .record_binding(last_key);
                // When / Then
                let owner = OptionOwner::Session(session);
                let repeat = option_number(&core, owner, b"repeat-time") as u32;
                let initial = option_number(&core, owner, b"initial-repeat-time") as u32;
                assert_eq!(
                    client.repeat_time(&binding, repeat, initial),
                    expected,
                    "case {repeatable}/{repeating}/{last_key:?}"
                );
            }
        }
    }

    mod assume_paste {
        use super::*;

        /// Given bracket paste or disabled timing, when checking assumed paste, then no terminal capability is needed.
        #[test]
        fn bracket_paste_and_zero_threshold_leave_assumed_paste_unchanged() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"paste");
            core.global_session_options()
                .borrow_mut()
                .set_default(&core, crate::config::options::OptionDef::find(b"assume-paste-time").unwrap());
            core.global_session_options()
                .borrow_mut()
                .set_number(b"assume-paste-time", 0);
            let mut client = Client::empty();
            client.session = Some(session);
            client
                .flags
                .insert(ClientFlags::ASSUME_PASTING | ClientFlags::BRACKET_PASTING);
            // When / Then
            let threshold = option_number(&core, OptionOwner::Session(session), b"assume-paste-time");
            assert!(!client.is_assume_paste(&core, threshold), "bracket paste became assumed paste");
            client
                .flags
                .remove(ClientFlags::BRACKET_PASTING);
            assert!(!client.is_assume_paste(&core, threshold), "disabled timing became assumed paste");
            assert!(
                client
                    .flags
                    .contains(ClientFlags::ASSUME_PASTING),
                "guard cleared existing paste state"
            );
        }
    }

    mod detachment {
        use super::*;

        /// Given an attached client with a byte session name, when detaching, then the message and name are retained.
        #[test]
        fn detach_keeps_message_type_and_raw_session_name_until_exit() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"work-\xff");
            let key = test_support::register_test_client_with_session(&core, b"attached", session);
            // When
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
            assert!(client.exit_msgtype == Some(MessageType::MSG_DETACHKILL), "detach message changed");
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
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"work");
            let key = test_support::register_test_client_with_flags_and_session(
                &core,
                b"exiting",
                ClientFlags::EXIT,
                Some(session),
            );
            // When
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
        let core = crate::app::core::test_support::test_core();
        let first = register_test_client(&core, b"first");
        let removed = register_test_client(&core, b"removed");
        let third = register_test_client(&core, b"third");
        let fourth = register_test_client(&core, b"fourth");
        let mut events = Vec::new();

        for key in ServerActions::new(&core).active_clients() {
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
        let core = crate::app::core::test_support::test_core();
        let first = register_test_client(&core, b"first");
        let second = register_test_client(&core, b"second");
        let third = register_test_client(&core, b"third");
        let fourth = register_test_client(&core, b"fourth");
        let mut visited = Vec::new();

        // When
        for key in ServerActions::new(&core).active_clients() {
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
    fn terminal_required() {
        use crate::error::Message;
        let core = crate::app::core::test_support::test_core();
        let key = core.with_registry_mut(|registry| registry.insert_client(Box::new(Client::empty())));

        let error = ClientView::new(&core, key)
            .open()
            .expect_err("non-terminal client opened");

        assert!(matches!(error.code(), Code::Client(ClientError::ConnectionTerminalRequired)));
        assert_eq!(error.message(), b"not a terminal");
    }

    /// Given the server's controlling terminal, when opened, then rejection precedes terminal flags.
    #[test]
    fn server_terminal_refused() {
        use crate::error::Message;
        let core = crate::app::core::test_support::test_core();
        let mut client = Client::empty();
        client.ttyname = Some(BString::from("/dev/tty"));
        let key = core.with_registry_mut(|registry| registry.insert_client(Box::new(client)));

        let error = ClientView::new(&core, key)
            .open()
            .unwrap_err();

        assert!(matches!(error.code(), Code::Client(ClientError::ConnectionTerminalInUse { .. })));
        assert_eq!(error.message(), b"can't use /dev/tty");
    }
}
