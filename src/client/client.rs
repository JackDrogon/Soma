use super::ClientBorrow;
use crate::client::client_state::ClientState;
use crate::config::options::OptionOwner;
use crate::emulator::drawing_context::DrawingContext;
use crate::emulator::screen_output::ScreenOutputCommand;
use crate::kernel::RootId;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::environment::Environment;
use crate::kernel::model_key::{ClientKey, SessionKey, WindowKey};
use crate::kernel::pane_id::PaneId;
use crate::kernel::theme::ClientTheme;
use crate::mux::options::OptionView;
use crate::runtime::deadline_state::DeadlineState;
use crate::runtime::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner};
use crate::tmux_transport::{PeerId, PeerSender};
use crate::tty::client_terminal::ClientTerminal;
use crate::tty::keys::tty_keys_build;
use crate::tty::{TtyFlags, TtyOutputCommand, TtyOutputContext, TtyOutputOptions};

use crate::kernel::mouse::MouseEvent;
use crate::runtime::witness::Descriptor;
use crate::text::number::scan_unsigned_prefix;
use bstr::{BStr, BString};
use nix::unistd::Pid;
use std::collections::VecDeque;
use std::ffi::CString;
use std::os::fd::{OwnedFd, RawFd};
use std::time::Duration;
use tokio::time::Instant;

use crate::config::key_bindings::{KeyBinding, KeyTableRef};
use crate::emulator::input::InputRequestId;
use crate::kernel::attributes::CellAttributes;
use crate::kernel::style::StyleRange;
use crate::kernel::style_line::StyleLine;
use crate::mux::session::Session;
use crate::tty::{Tty, TtyCode};

use crate::kernel::geometry::{Point, Size};

use crate::kernel::colour::{Colour, ColourEscapeFacts, ThemeColour};
use crate::platform::bytes::build_c_string;
use crate::platform::log::LogBytes;
use crate::platform::shell::checkshell;
use crate::tty::features::TerminalFeatures;
use crate::tty::term::TermFlags;
use crate::tty::tty_state::TtyState;
use jiff::Timestamp;

/// stdin and stdout as identification handed them over.
///
/// A descriptor lives here from its `MSG_IDENTIFY_STDIN`/`STDOUT` message
/// until `MSG_IDENTIFY_DONE` passes it to the TTY resource or to a control
/// endpoint. A client that dies in between still owns what it was given, so
/// emptying a slot -- by handing it on, by replacing it, or by dropping the
/// client -- is the only thing that can close the descriptor in it.
#[derive(Default)]
pub struct IdentifiedDescriptors {
    stdin: Option<Descriptor<OwnedFd>>,
    stdout: Option<Descriptor<OwnedFd>>,
}

impl IdentifiedDescriptors {
    /// Transfers pending identified stdin to its next owner; `None` means absent or already handed off.
    pub fn take_stdin(&mut self) -> Option<Descriptor<OwnedFd>> {
        self.stdin
            .take()
    }

    /// Transfers pending identified stdout to its next owner; the emptied slot no longer closes it.
    pub fn take_stdout(&mut self) -> Option<Descriptor<OwnedFd>> {
        self.stdout
            .take()
    }

    /// Replacement drops the displaced descriptor, including when identification clears the slot.
    pub(crate) fn replace_stdin(&mut self, descriptor: Option<Descriptor<OwnedFd>>) {
        self.stdin = descriptor;
    }

    /// Owns the new stdout slot and closes any displaced descriptor; `None` clears identification's hold.
    pub(crate) fn replace_stdout(&mut self, descriptor: Option<Descriptor<OwnedFd>>) {
        self.stdout = descriptor;
    }

    /// Whether identification still owns stdin, rather than having transferred it to a terminal/control endpoint.
    pub(crate) fn has_stdin(&self) -> bool {
        self.stdin
            .is_some()
    }

    /// Whether identification still owns stdout, rather than having transferred it to a control endpoint.
    pub(crate) fn has_stdout(&self) -> bool {
        self.stdout
            .is_some()
    }
}

/// Identity, identified descriptors and exit policy from C's `struct client`, without lifecycle orchestration.
///
/// The process driver owns the peer socket and terminal resource; this component owns only send capability,
/// pending identify descriptors and captured exit bytes. The aggregate performs drain and close sequencing.
pub(crate) struct PeerIdentity {
    name: Option<BString>,
    peer: Option<PeerSender>,
    /// Accepted socket credentials, with `u32::MAX` standing for an unavailable identity.
    peer_uid: u32,
    /// Accepted socket group, with `u32::MAX` standing for an unavailable identity.
    peer_gid: u32,
    user: Option<BString>,
    /// Client-reported process ID; zero until the identify message supplies it.
    pid: Pid,
    /// The TTY root's descriptor, aliased for the terminal code that still
    /// asks the client for it. This is a borrow and never an owner: it is set
    /// once the resource table has taken stdin, and cleared when that resource
    /// closes.
    fd: Option<RawFd>,
    identified: IdentifiedDescriptors,
    creation_time: Timestamp,
    /// Stable tie-break token for the exit deadline, not a scheduled time or an armed-state indicator.
    exit_deadline_order: Option<DeadlineDispatchOrder>,
    exit_reply: ExitReply,
    /// Latches loss before callbacks can re-enter teardown; it is never reset for this peer identity.
    teardown_started: bool,
}

impl Default for PeerIdentity {
    fn default() -> Self {
        Self {
            name: None,
            peer: None,
            peer_uid: u32::MAX,
            peer_gid: u32::MAX,
            user: None,
            pid: Pid::from_raw(0),
            fd: Some(0),
            identified: IdentifiedDescriptors::default(),
            creation_time: Timestamp::UNIX_EPOCH,
            exit_deadline_order: None,
            exit_reply: ExitReply::default(),
            teardown_started: false,
        }
    }
}

impl PeerIdentity {
    /// Builds an unidentified slot; accept-time setup must supply credentials, timestamps, peer and deadline order.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Borrows the assigned raw client name; before identification returns empty
    /// bytes without inventing a process/TTY name.
    pub(crate) fn name(&self) -> &[u8] {
        self.name
            .as_ref()
            .map_or(b"", |name| name.as_slice())
    }

    /// Commits the identified name, using the process identity when no terminal name was supplied.
    pub(crate) fn identify_name(&mut self, terminal_name: Option<BString>) {
        self.name = Some(terminal_name.unwrap_or_else(|| format!("client-{}", self.pid).into()));
    }

    /// Snapshots the accepted peer identity, or `None` after its sender is
    /// removed during loss; the process driver owns the underlying socket.
    pub(crate) fn peer_id(&self) -> Option<PeerId> {
        self.peer
            .as_ref()
            .map(PeerSender::id)
    }

    /// Clones send capability for use after the client borrow ends; `None` after loss removes this slot's sender.
    pub(crate) fn peer_sender(&self) -> Option<PeerSender> {
        self.peer
            .clone()
    }

    /// Stores the driver's accepted peer sender; socket ownership and closing remain with the process driver.
    pub(crate) fn set_peer(&mut self, peer: PeerSender) {
        self.peer = Some(peer);
    }

    /// Removes send capability without closing the peer; the root chooses when to close or drop it.
    pub(crate) fn take_peer(&mut self) -> Option<PeerSender> {
        self.peer
            .take()
    }

    /// The immutable user identity captured when the peer was accepted.
    pub(crate) fn peer_uid(&self) -> u32 {
        self.peer_uid
    }

    /// Captures the accepted socket's UID before identify/ACL checks; `u32::MAX` denotes unavailable credentials.
    pub(crate) fn set_peer_uid(&mut self, uid: u32) {
        self.peer_uid = uid;
    }

    /// The immutable group identity captured when the peer was accepted.
    pub(crate) fn peer_gid(&self) -> u32 {
        self.peer_gid
    }

    /// Captures the accepted socket's GID before identify/ACL checks; `u32::MAX` denotes unavailable credentials.
    pub(crate) fn set_peer_gid(&mut self, gid: u32) {
        self.peer_gid = gid;
    }

    /// Client-reported process ID, independent of socket credentials; zero before PID identification.
    pub(crate) fn pid(&self) -> Pid {
        self.pid
    }

    /// Records `MSG_IDENTIFY_CLIENTPID` before the fallback `client-PID` name is chosen.
    pub(crate) fn set_pid(&mut self, pid: Pid) {
        self.pid = pid;
    }

    /// Borrows the cached raw peer user name; `None` means the UID lookup has
    /// not supplied a name, while an empty cached name remains `Some`.
    pub(crate) fn user(&self) -> Option<&BStr> {
        self.user
            .as_ref()
            .map(|user| BStr::new(user.as_slice()))
    }

    /// Caches the user name looked up from the peer uid; later reads reuse it.
    pub(crate) fn remember_user(&mut self, user: BString) -> &BStr {
        BStr::new(
            self.user
                .insert(user)
                .as_slice(),
        )
    }

    /// Borrows the numeric TTY descriptor alias; it never owns or closes the
    /// resource. `None` is set before identify handoff and after resource close.
    pub(crate) fn fd(&self) -> Option<RawFd> {
        self.fd
    }

    /// Records a non-owning alias only while the terminal resource keeps the descriptor open.
    pub(crate) fn set_fd(&mut self, fd: RawFd) {
        self.fd = Some(fd);
    }

    /// Clears only the borrowed descriptor alias after resource handoff/close,
    /// never closing the resource table's independently owned descriptor.
    pub(crate) fn forget_fd(&mut self) {
        self.fd = None;
    }

    /// Lends pending descriptor slots for identify replacement or ownership handoff, not terminal I/O.
    pub(crate) fn identified(&mut self) -> &mut IdentifiedDescriptors {
        &mut self.identified
    }

    /// Takes pending stdin then stdout; callers drop them in that order at the teardown boundary.
    pub(crate) fn take_identified(&mut self) -> (Option<Descriptor<OwnedFd>>, Option<Descriptor<OwnedFd>>) {
        (
            self.identified
                .take_stdin(),
            self.identified
                .take_stdout(),
        )
    }

    /// Wall-clock accept time used to order clients; the empty slot starts at the Unix epoch.
    pub(crate) fn creation_time(&self) -> Timestamp {
        self.creation_time
    }

    /// Commits the accept-time wall-clock sample before initializing activity from the same sample.
    pub(crate) fn set_creation_time(&mut self, time: Timestamp) {
        self.creation_time = time;
    }

    /// Exit deadline's stable dispatch order; `None` before accept-time setup, unrelated to whether it is armed.
    pub(crate) fn exit_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.exit_deadline_order
    }

    /// Assigns the exit deadline's accept-time tie-break token without arming its ten-second timer.
    pub(crate) fn set_exit_deadline_order(&mut self, order: DeadlineDispatchOrder) {
        self.exit_deadline_order = Some(order);
    }

    /// Borrows the complete pending reply, including its captured bytes.
    pub(crate) fn exit_reply(&self) -> &ExitReply {
        &self.exit_reply
    }

    /// Changes the pending reply without requesting exit or running lifecycle effects.
    pub(crate) fn exit_reply_mut(&mut self) -> &mut ExitReply {
        &mut self.exit_reply
    }

    /// Whether loss has already crossed its one-way admission boundary, even while callbacks retain the client.
    pub(crate) fn teardown_started(&self) -> bool {
        self.teardown_started
    }

    /// Latches loss before callback dispatch so recursive loss cannot start teardown again.
    pub(crate) fn set_teardown_started(&mut self) {
        self.teardown_started = true;
    }

    /// The name the client identified with; `None` differs from an empty name in logs.
    pub(crate) fn assigned_name(&self) -> Option<&BStr> {
        self.name
            .as_ref()
            .map(|name| BStr::new(name.as_slice()))
    }
}

/// Server-side state for one accepted client peer, mirroring `struct client`.
///
/// Owns terminal/protocol state but refers to sessions/windows by registry
/// keys; detaching a client does not destroy its session or panes. Active-list,
/// queue, file and event pins keep storage alive through callbacks, and final
/// reclamation waits for terminal/control close barriers and deferred free.
pub struct Client {
    peer_identity: PeerIdentity,
    pause_age: u32,
    terminal: ClientTerminal,
    input: Input,
    status_entries: [StyleLine; 5],
    format_cycle_deadline_order: Option<DeadlineDispatchOrder>,
    theme: ClientTheme,
    /// Resolved value of each `ThemeColour`; never itself a theme colour.
    theme_colours: [Colour; ThemeColour::COUNT],
    redraw: usize,
    environ: Environment,
    /// Last path sent to the outer terminal, distinct from the client's identified working directory.
    path: Option<BString>,
    cwd: Option<BString>,
    flags: ClientFlags,
    session: Option<SessionKey>,
    last_session: Option<SessionKey>,
    /// Per-client source-file nesting depth; callers enforce the command's limit before incrementing.
    source_file_depth: usize,
    /// Public pane IDs awaiting a response to this client's clipboard query, not registry keys or pane owners.
    clipboard_panes: Vec<u32>,
    /// Non-owning root identity for deferred dispatch; absent before registration or after identity is cleared.
    core_handle: Option<RootId>,
    model_key: Option<ClientKey>,
}

impl Drop for Client {
    /// Keeps the pre-split teardown order for owners with side effects when a client is dropped
    /// directly (the normal path has already emptied them): peer sender, identified
    /// stdin then stdout, then the components in declaration order (terminal → input).
    /// The root declares presentation companions immediately after client storage.
    fn drop(&mut self) {
        self.release_connection_owners();
    }
}

impl Client {
    /// Lends peer identity state for identification and lifecycle updates.
    pub(crate) fn peer_identity_mut(&mut self) -> &mut PeerIdentity {
        &mut self.peer_identity
    }

    /// Lends input state for deadline setup and paste expiration.
    pub(crate) fn input_mut(&mut self) -> &mut Input {
        &mut self.input
    }

    /// Replaces the identified working directory without resolving it.
    pub(crate) fn set_cwd(&mut self, cwd: Option<BString>) {
        self.cwd = cwd;
    }

    /// Lends the identified environment for entry updates.
    pub(crate) fn environ_mut(&mut self) -> &mut Environment {
        &mut self.environ
    }

    /// Replaces the identified environment at the caller's lifecycle boundary.
    pub(crate) fn set_environ(&mut self, environ: Environment) {
        self.environ = environ;
    }

    /// Lends pending clipboard pane IDs without resolving their owners.
    pub(crate) fn clipboard_panes_mut(&mut self) -> &mut Vec<u32> {
        &mut self.clipboard_panes
    }

    /// Releases a removed owner's registration before input and view destruction can reenter the root.
    /// Endpoint barriers must already be complete; this consumes client storage outside its registry borrow.
    pub fn release_owner(mut self: Box<Self>, tty: &TtyState) {
        self.core_handle = None;
        self.model_key = None;
        self.release_connection_owners();
        if let Some(term) = self
            .tty_mut()
            .take_term()
        {
            term.release(tty);
        }
        if let Some(table) = self.clear_key_table() {
            table.release();
        }
    }

    /// Keeps peer/identified descriptor destruction before terminal and prompt teardown.
    fn release_connection_owners(&mut self) {
        drop(
            self.peer_identity
                .take_peer(),
        );
        let (stdin, stdout) = self
            .peer_identity
            .take_identified();
        drop(stdin);
        drop(stdout);
    }
    /// Commits one expanded theme colour at the formatter's original exclusive client borrow.
    ///
    /// # Panics
    /// Panics if the client is absent or its registry is already borrowed.
    pub fn set_format_theme_colour(
        clients: &crate::client::client_state::ClientState,
        key: ClientKey,
        colour: ThemeColour,
        value: Colour,
    ) {
        let mut clients = clients
            .registry()
            .borrow_mut();
        clients
            .client_mut(key)
            .expect("client is registered")
            .set_theme_colour(colour, value);
    }

    /// Requests the full client refresh used by attach and terminal changes.
    pub fn request_redraw(&mut self) {
        self.flags
            .insert(ClientFlags::ALL_REDRAW);
    }

    /// Requests a status refresh without forcing the window to redraw.
    pub fn request_status_redraw(&mut self) {
        self.flags
            .insert(ClientFlags::REDRAW_STATUS);
    }

    /// A client with no peer, session, terminal resource, or pending work.
    pub(crate) fn empty() -> Client {
        Client {
            peer_identity: PeerIdentity::new(),
            pause_age: 0,
            terminal: ClientTerminal::new(),
            input: Input::new(),
            status_entries: std::array::from_fn(|_| StyleLine::default()),
            format_cycle_deadline_order: None,
            theme: ClientTheme::THEME_UNKNOWN,
            theme_colours: [Colour::Default; ThemeColour::COUNT],
            redraw: 0,
            environ: Environment::default(),
            path: None,
            cwd: None,
            flags: ClientFlags::empty(),
            session: None,
            last_session: None,
            source_file_depth: 0,
            clipboard_panes: Vec::new(),
            core_handle: None,
            model_key: None,
        }
    }

    /// Snapshots the registered root handle and client key for later identity
    /// dispatch. Both must have been assigned and not cleared by deferred free.
    ///
    /// # Panics
    /// Panics before registration or after either part of the identity has been cleared.
    pub fn registry_identity(&self) -> (RootId, ClientKey) {
        (
            self.core_handle
                .expect("client missing core handle"),
            self.model_key
                .expect("client missing model key"),
        )
    }

    /// Publishes the client's root/key together with its TTY's matching identity
    /// after insertion, before terminal callbacks can address the client.
    pub(crate) fn set_registry_identity(&mut self, core: RootId, key: ClientKey) {
        self.core_handle = Some(core);
        self.model_key = Some(key);
        self.tty_mut()
            .set_client_identity(core, key);
    }

    /// Borrows the assigned raw client name; before identification returns empty
    /// bytes without inventing a process/TTY name.
    pub fn name(&self) -> &[u8] {
        self.peer_identity
            .name()
    }

    /// Commits the identified name, using the process identity when no terminal name was supplied.
    pub(super) fn identify_name(&mut self, terminal_name: Option<BString>) {
        self.peer_identity
            .identify_name(terminal_name);
        crate::log_debug!("client {self:p} name is {}", LogBytes::new(self.name()));
    }

    /// Borrows the identified terminal path, or empty bytes when none was
    /// supplied or teardown has released it; no descriptor ownership transfers.
    pub fn tty_name(&self) -> &[u8] {
        self.terminal
            .tty_name()
    }

    /// Snapshots the accepted peer identity, or `None` after its sender is
    /// removed during loss; the process driver owns the underlying socket.
    pub fn peer_id(&self) -> Option<PeerId> {
        self.peer_identity
            .peer_id()
    }

    /// Clones peer send capability beyond this borrow; `None` once loss has removed the stored sender.
    pub(crate) fn peer_sender(&self) -> Option<PeerSender> {
        self.peer_identity
            .peer_sender()
    }

    /// The immutable user identity captured when the peer was accepted.
    pub fn peer_uid(&self) -> u32 {
        self.peer_identity
            .peer_uid()
    }

    /// The immutable group identity captured when the peer was accepted.
    pub fn peer_gid(&self) -> u32 {
        self.peer_identity
            .peer_gid()
    }

    /// Lends descriptors still owned by identification; taking a slot transfers ownership, not a raw-fd alias.
    pub fn identified(&mut self) -> &mut IdentifiedDescriptors {
        self.peer_identity
            .identified()
    }

    /// Retains a separate key-table owner for use across callbacks.
    pub fn key_table_ref(&self) -> Option<KeyTableRef> {
        self.input
            .key_table_ref()
    }

    /// Borrows the selected table for a non-reentrant projection without retaining an owner.
    pub fn key_table(&self) -> Option<&KeyTableRef> {
        self.input
            .key_table()
    }

    /// Installs a table and returns the previous owner for release outside the registry borrow.
    pub fn set_key_table(&mut self, key_table: KeyTableRef) -> Option<KeyTableRef> {
        self.input
            .set_key_table(key_table)
    }

    /// Port of `server_client_key_table_activity_diff()`: elapsed milliseconds at this client's activity sample.
    /// Negative deltas floor then wrap into the unsigned timeout value, as in C.
    ///
    /// # Panics
    /// Panics if no counted key-table reference is installed.
    pub fn key_table_activity_diff(&self) -> u64 {
        self.input
            .key_table_activity_diff()
    }

    /// Port of `server_client_is_bracket_paste()`: applies timing/flag transitions using
    /// this client's diagnostic name; delimiters return false, contents true.
    pub fn is_bracket_paste(&mut self, core: ClientBorrow<'_>, key: Key) -> bool {
        let (identity, input, flags) = (&self.peer_identity, &mut self.input, &mut self.flags);
        let name = identity.name();
        let now = core
            .clock()
            .now();
        input.is_bracket_paste(now, flags, key, name)
    }

    /// Port of `server_client_is_assume_paste()`: compares consecutive activity samples
    /// with a millisecond threshold. Explicit bracket paste, disabled inference
    /// or a terminal with bracket-paste support bypasses inferred-paste updates.
    pub fn is_assume_paste(&mut self, core: ClientBorrow<'_>, threshold: i64) -> bool {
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
            .tty()
            .term()
            .has(TtyCode::TTYC_ENBP);
        let (identity, input, flags) = (&self.peer_identity, &mut self.input, &mut self.flags);
        let name = identity.name();
        let now = core
            .clock()
            .now();
        input.is_assume_paste(now, flags, threshold, has_bracket_paste, name)
    }

    /// Port of `server_client_repeat_time()`: selects milliseconds for the
    /// initial or continuing repeat of this binding. Nonrepeatable bindings or
    /// repeat zero disable it; only the same last binding counts as continuing.
    pub fn repeat_time(&self, binding: &KeyBinding, repeat: u32, initial: u32) -> u32 {
        if !binding.repeat() || repeat == 0 {
            return 0;
        }
        let continuing_repeat = self
            .flags
            .intersects(ClientFlags::REPEAT)
            && binding.key() == self.last_key();
        if initial != 0 && !continuing_repeat {
            return initial;
        }
        repeat
    }

    /// Port of `server_client_start_exit_timer()`: arms one ten-second flush/
    /// exit deadline without restarting an existing one. Requires registered
    /// client identity and its creation-time deadline ordering token.
    ///
    /// # Panics
    /// Panics if registration has not supplied the client key or exit order, or deadline storage is borrowed.
    pub fn start_exit_timer(&self, deadlines: &DeadlineState) {
        let key = self
            .model_key
            .expect("client missing model key");
        let owner = DeadlineOwner::Client(key);
        let records = deadlines.records();
        if records
            .borrow()
            .is_armed(owner, DeadlineKind::ClientExit)
        {
            return;
        }
        let order = self
            .peer_identity
            .exit_deadline_order()
            .expect("client missing exit deadline order");
        let at = Instant::now() + Duration::from_secs(10);
        records
            .borrow_mut()
            .register(owner, DeadlineKind::ClientExit, order, at);
    }

    /// Releases the client's counted key-table reference at client teardown.
    pub fn clear_key_table(&mut self) -> Option<KeyTableRef> {
        self.input
            .clear_key_table()
    }

    /// Clears loss-time peer identity and input state, transferring the table for release after the borrow.
    pub fn clear_loss_state(&mut self) -> Option<KeyTableRef> {
        self.path = None;
        self.cwd = None;
        self.peer_identity
            .exit_reply_mut()
            .release_bytes();
        self.clear_key_table()
    }

    /// Returns the stored attached-session key without checking whether it still resolves.
    pub fn session_key(&self) -> Option<SessionKey> {
        self.session
    }

    /// Commits attachment history before focus, sizing and notification effects.
    pub fn commit_attachment(&mut self, previous: Option<SessionKey>, session: Option<SessionKey>) {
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
    ///
    /// # Panics
    /// Panics if a supplied session has not been registered.
    pub fn set_session(&mut self, session: Option<&Session>) {
        self.session = session.map(|session| {
            session
                .key()
                .expect("client session must be registered")
        });
    }

    /// Returns the stored previous-session key without checking whether it still resolves.
    pub fn last_session_key(&self) -> Option<SessionKey> {
        self.last_session
    }

    /// Records attachment history without resolving a session during the client borrow.
    pub fn set_last_session_key(&mut self, session: Option<SessionKey>) {
        self.last_session = session;
    }

    /// Records the previous session without changing the current attachment.
    ///
    /// # Panics
    /// Panics if a supplied session has not been registered.
    pub fn set_last_session(&mut self, session: Option<&Session>) {
        self.last_session = session.map(|session| {
            session
                .key()
                .expect("client last session must be registered")
        });
    }

    /// Returns the stored pan-window key without checking whether it still resolves.
    pub fn pan_window_key(&self) -> Option<WindowKey> {
        self.input
            .pan_window_key()
    }

    /// Selects the window whose cell offsets `pan` applies to; `None` restores automatic viewport tracking.
    pub fn set_pan_window_key(&mut self, window: Option<WindowKey>) {
        self.input
            .set_pan_window_key(window);
    }
    pub fn tty(&self) -> &Tty {
        self.terminal
            .tty()
    }

    pub fn tty_mut(&mut self) -> &mut Tty {
        self.terminal
            .tty_mut()
    }

    /// Invalidates an opened terminal without holding the admission borrow during output dispatch.
    ///
    /// # Panics
    /// Panics if the registered client is absent or client storage is incompatibly borrowed.
    pub fn invalidate_terminal_if_opened(core: ClientBorrow<'_>, key: ClientKey) {
        let opened = core.with_clients(|clients| {
            clients
                .client(key)
                .expect("theme client disappeared")
                .tty()
                .flags()
                .contains(TtyFlags::OPENED)
        });
        if opened {
            core.output()
                .send(key, TtyOutputCommand::Invalidate);
        }
    }

    /// Keeps the OPENED check and key-trie replacement in one mutable client borrow.
    ///
    /// # Panics
    /// Panics if the client is absent or client/global-option storage has a conflicting borrow.
    pub fn rebuild_terminal_keys_if_opened(core: ClientBorrow<'_>, key: ClientKey) {
        core.with_clients_mut(|clients| {
            let client = clients
                .client_mut(key)
                .expect("key table client disappeared");
            if client
                .tty()
                .flags()
                .contains(TtyFlags::OPENED)
            {
                let globals = core
                    .mux()
                    .globals();
                let user_keys = globals
                    .global_options()
                    .borrow()
                    .array_items(b"user-keys");
                tty_keys_build(core.characters(), user_keys, client.tty_mut());
            }
        });
    }

    pub fn terminal_started(&self) -> bool {
        self.terminal
            .started()
    }

    /// Lends the owned terminal component for capability discovery without exposing client orchestration.
    pub fn terminal_mut(&mut self) -> &mut ClientTerminal {
        &mut self.terminal
    }

    pub fn terminal_cell_pixels(&self) -> Option<Size> {
        self.terminal
            .cell_pixels()
    }

    pub fn terminal_height(&self) -> Option<u32> {
        self.terminal
            .height()
    }

    pub fn terminal_colours(&self) -> Option<u32> {
        self.terminal
            .colours()
    }

    pub fn has_terminal_description(&self) -> bool {
        self.terminal
            .has_term()
    }

    pub fn terminal_has_capability(&self, name: &[u8]) -> bool {
        self.terminal
            .has_capability(name)
    }

    /// Queries the installed description and live client flags, regardless of STARTED.
    ///
    /// # Panics
    /// Panics if this client has no terminal description.
    pub fn terminal_feature_present(&self, name: &[u8]) -> bool {
        crate::tty::features::tty_feature_present(
            self.tty()
                .term(),
            self.flags(),
            name,
        )
    }

    /// Lists raw identify features before exclusions, even without a terminal description or STARTED.
    pub fn terminal_features_text(&self) -> BString {
        crate::tty::features::tty_get_features(self.term_features())
            .into_bytes()
            .into()
    }

    /// Borrows cached format ranges for the five supported status rows, including inactive rows.
    pub fn status_entries(&self) -> &[StyleLine; 5] {
        &self.status_entries
    }

    /// Copies the matching range so a later status redraw cannot invalidate it.
    /// Port of `status_get_range()`; unknown rows and columns outside cached ranges return `None`.
    pub fn status_range(&self, column: u32, row: u32) -> Option<StyleRange> {
        let entry = self
            .status_entries
            .get(row as usize)?;
        entry
            .ranges()
            .get_range(column)
            .copied()
    }

    /// Resets the line caches at the caller's status initialization or release point.
    pub fn reset_status_entries(&mut self) {
        self.status_entries = std::array::from_fn(|_| StyleLine::default());
    }

    /// Detaches cached status rows; the UI caller detaches its screen in the same joint borrow.
    pub fn take_status_entries(&mut self) -> [StyleLine; 5] {
        std::mem::take(&mut self.status_entries)
    }

    /// Restores cached status rows alongside the UI screen after detached drawing has finished.
    pub fn restore_status_entries(&mut self, entries: [StyleLine; 5]) {
        self.status_entries = entries;
    }

    /// Lends the FIFO of parser-owned terminal reply requests; removal does not destroy the parser's request owner.
    pub fn input_requests_mut(&mut self) -> &mut VecDeque<InputRequestId> {
        self.input
            .input_requests_mut()
    }

    /// Non-owning registry identity; `None` before registration or once deferred cleanup clears it.
    pub fn key(&self) -> Option<ClientKey> {
        self.model_key
    }

    /// Client-reported process ID, not the server PID or a pane child; zero before PID identification.
    pub fn pid(&self) -> Pid {
        self.peer_identity
            .pid()
    }

    /// Borrows the cached raw peer user name; `None` means the UID lookup has
    /// not supplied a name, while an empty cached name remains `Some`.
    pub fn user(&self) -> Option<&BStr> {
        self.peer_identity
            .user()
    }

    /// Borrows identified working-directory bytes, or `None` before identify
    /// supplies them or after teardown. Resolution/fallback is a separate operation.
    pub fn cwd(&self) -> Option<&BStr> {
        self.cwd
            .as_ref()
            .map(|cwd| BStr::new(cwd.as_slice()))
    }

    /// Borrows the environment received during identify for format, working-directory and spawn decisions.
    pub fn environ(&self) -> &Environment {
        &self.environ
    }

    /// Wall-clock accept time used for client ordering; an uninitialized client uses the Unix epoch.
    pub fn creation_time(&self) -> Timestamp {
        self.peer_identity
            .creation_time()
    }

    /// Last committed wall-clock activity sample, initially the accept time for a registered client.
    pub fn activity_time(&self) -> Timestamp {
        self.input
            .activity_time()
    }

    /// Updates activity without shifting key history; accept/wakeup paths use this instead of recording a key.
    pub(crate) fn touch_activity(&mut self, time: Timestamp) {
        self.input
            .touch_activity(time);
    }

    /// Records the preceding key timestamp before committing this input's activity.
    pub fn record_key_activity(&mut self, time: Timestamp) {
        self.input
            .record_key_activity(time);
    }

    /// Last terminal-reported light/dark theme; `THEME_UNKNOWN` before a report arrives.
    pub fn theme(&self) -> ClientTheme {
        self.theme
    }

    /// Commits the reported theme without resolving colours or firing notifications.
    pub(crate) fn set_theme(&mut self, theme: ClientTheme) {
        self.theme = theme;
    }

    /// Borrows the resolved palette indexed by `ThemeColour`; entries remain valid only for this client borrow.
    pub(crate) fn theme_colours(&self) -> &[Colour; ThemeColour::COUNT] {
        &self.theme_colours
    }

    /// Commits the caller-resolved palette without expanding formats or notifying clients.
    pub(crate) fn set_theme_colours(&mut self, colours: [Colour; ThemeColour::COUNT]) {
        self.theme_colours = colours;
    }

    /// Commits one resolved slot; option lookup and expansion stay outside the client borrow.
    pub(crate) fn set_theme_colour(&mut self, colour: ThemeColour, value: Colour) {
        self.theme_colours[colour.index()] = value;
    }

    /// Samples one client's theme entry and terminal depth during the caller's
    /// existing shared borrow. Unopened or absent terminals allow full colour.
    pub fn colour_escape_facts(&self, colour: Colour) -> ColourEscapeFacts {
        let tty = self.tty();
        let term_flags = if tty
            .flags()
            .contains(TtyFlags::OPENED)
            && tty.has_term()
        {
            tty.term()
                .flags()
        } else {
            TermFlags::COLOURS_256 | TermFlags::RGB_COLOURS
        };
        let theme_colour = match colour {
            Colour::Theme(theme) => Some(self.theme_colours()[theme.index()]),
            _ => None,
        };
        ColourEscapeFacts {
            theme_colour,
            rgb: term_flags.contains(TermFlags::RGB_COLOURS),
            colours_256: term_flags.contains(TermFlags::COLOURS_256),
        }
    }

    /// Borrows the client's TERM name as identified, distinct from a terminal
    /// reply's type. Missing identification/teardown returns `None`.
    pub fn term_name(&self) -> Option<&BStr> {
        self.terminal
            .term_name()
    }

    /// Borrows terminal-type reply bytes used for feature matching, or `None`
    /// before a reply/after teardown; the identified TERM name is independent.
    pub fn term_type(&self) -> Option<&BStr> {
        self.terminal
            .term_type()
    }

    pub fn term_caps(&self) -> &[BString] {
        self.terminal
            .term_caps()
    }

    pub fn written(&self) -> usize {
        self.terminal
            .written()
    }

    pub fn discarded(&self) -> usize {
        self.terminal
            .discarded()
    }

    /// Control output's age threshold in milliseconds (not the seconds shown
    /// in user-visible flags); zero permits pausing the first positively aged block.
    pub fn pause_age(&self) -> u32 {
        self.pause_age
    }

    /// Nesting scopes entered for this client's source-file commands; zero before any source is admitted.
    pub fn source_file_depth(&self) -> usize {
        self.source_file_depth
    }

    /// Stable tie-break order for status format cycling, absent before setup; not the cycle interval.
    pub fn format_cycle_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.format_cycle_deadline_order
    }

    /// Records the format-cycle deadline order without arming it.
    pub fn set_format_cycle_deadline_order(&mut self, order: DeadlineDispatchOrder) {
        self.format_cycle_deadline_order = Some(order);
    }

    /// Borrows the pending reply; inspecting it neither requests exit nor waits for output to drain.
    pub fn exit_reply(&self) -> &ExitReply {
        self.peer_identity
            .exit_reply()
    }

    /// Borrows the numeric TTY descriptor alias; it never owns or closes the
    /// resource. `None` is set before identify handoff and after resource close.
    pub fn fd(&self) -> Option<RawFd> {
        self.peer_identity
            .fd()
    }

    pub fn effective_features(&self) -> TerminalFeatures {
        self.terminal
            .effective_features()
    }

    /// Features as added, before explicit exclusions are removed (C `c->term_features`).
    pub(crate) fn term_features(&self) -> TerminalFeatures {
        self.terminal
            .term_features()
    }

    /// The name the client identified with; `None` differs from an empty name in logs.
    pub fn assigned_name(&self) -> Option<&BStr> {
        self.peer_identity
            .assigned_name()
    }

    /// Caches the user name looked up from the peer uid; later reads reuse it.
    pub fn remember_user(&mut self, user: BString) -> &BStr {
        self.peer_identity
            .remember_user(user)
    }

    /// Borrows parser-owned terminal reply request IDs in arrival order, without retaining their owners.
    pub fn input_requests(&self) -> &VecDeque<InputRequestId> {
        self.input
            .input_requests()
    }

    /// Records normal-exit status without requesting exit or changing detach/shutdown policy.
    /// Detach and shutdown ignore the status because C never sends it in those replies.
    pub fn set_exit_status(&mut self, code: i32) {
        self.peer_identity
            .exit_reply_mut()
            .set_status(code);
    }

    /// Requests loop-driven exit after pending output drains; does not close transports or destroy the session.
    pub fn request_exit(&mut self) {
        self.flags
            .insert(ClientFlags::EXIT);
    }

    /// Stores a normal-exit message before requesting exit; status and reply kind remain unchanged.
    /// Detach and shutdown ignore the message because C never sends it in those replies.
    pub fn exit_with_message(&mut self, message: BString) {
        self.peer_identity
            .exit_reply_mut()
            .set_message(message);
        self.flags
            .insert(ClientFlags::EXIT);
    }

    /// Commits detach after the root view resolves the attached session's name.
    pub fn request_detach(&mut self, mode: DetachMode, session_name: BString) {
        self.flags
            .insert(ClientFlags::EXIT);
        *self
            .peer_identity
            .exit_reply_mut() = ExitReply::Detach {
            mode,
            session: session_name,
        };
    }

    /// Selects the server-shutdown exit frame and requests exit; output drain
    /// and descriptor teardown remain the client loop's responsibility.
    pub fn request_shutdown_exit(&mut self) {
        self.flags
            .insert(ClientFlags::EXIT);
        *self
            .peer_identity
            .exit_reply_mut() = ExitReply::Shutdown;
    }

    /// Adds only redraw parts; callers retain responsibility for when rendering runs.
    ///
    /// # Panics
    /// Panics in debug builds if `parts` includes flags other than redraw, scrollbar redraw or forced status.
    pub fn request_redraw_of(&mut self, parts: ClientFlags) {
        let redraw_mask = ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE;
        debug_assert!(redraw_mask.contains(parts), "non-redraw client flags requested: {parts:?}");
        self.flags
            .insert(parts);
    }

    /// Snapshot of protocol, lifecycle and redraw bits, including unknown retained wire bits; not just user flags.
    pub fn flags(&self) -> ClientFlags {
        self.flags
    }

    /// Port of `server_client_get_flags()`: renders only user-visible flags in fixed order, without a trailing comma.
    /// Uses owned bytes instead of C's shared static buffer so later calls cannot overwrite the result.
    pub fn flags_text(&self) -> BString {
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
                (self.pause_age() / 1000)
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

    /// Records attachment protocol state only; session assignment and attach notifications are separate effects.
    pub fn mark_attached(&mut self, attached: bool) {
        self.flags
            .set(ClientFlags::ATTACHED, attached);
    }

    /// Changes input/command read-only policy without notifying the peer or altering attachment.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.flags
            .set(ClientFlags::READ_ONLY, read_only);
    }

    /// Marks the peer unavailable to ordinary client work; lifecycle orchestration still owns removal and cleanup.
    pub(crate) fn mark_dead(&mut self) {
        self.flags
            .insert(ClientFlags::DEAD);
    }

    /// Records that exit framing has been initiated so the loop does not send a second exit frame.
    pub fn mark_exited(&mut self) {
        self.flags
            .insert(ClientFlags::EXITED);
    }

    /// Records UTF-8 terminal/output support while preserving other identify and lifecycle flags.
    pub fn mark_utf8(&mut self) {
        self.flags
            .insert(ClientFlags::UTF8);
    }

    /// Marks whole-client dimensions as changed for the loop's resize notification pass.
    pub fn note_size_changed(&mut self) {
        self.flags
            .insert(ClientFlags::SIZE_CHANGED);
    }

    /// Marks a control client's per-window size override as changed, independently of whole-client dimensions.
    pub fn note_window_size_changed(&mut self) {
        self.flags
            .insert(ClientFlags::WINDOW_SIZE_CHANGED);
    }

    /// Records effective status suppression (for example insufficient height or control mode), not the status option.
    pub fn set_status_off(&mut self, off: bool) {
        self.flags
            .set(ClientFlags::STATUS_OFF, off);
    }

    /// Marks input/redraw suspension only; the caller must separately stop terminal I/O and send suspend framing.
    pub fn suspend(&mut self) {
        self.flags
            .insert(ClientFlags::SUSPENDED);
    }

    /// Clears suspension on wakeup/unlock; restarting the terminal and requesting redraw remain caller effects.
    pub(crate) fn resume(&mut self) {
        self.flags
            .remove(ClientFlags::SUSPENDED);
    }

    /// Records outer-terminal focus before pane focus propagation; does not emit focus events itself.
    pub fn set_focused(&mut self, focused: bool) {
        self.flags
            .set(ClientFlags::FOCUSED, focused);
    }

    /// Changes repeat-mode eligibility only; key-table selection and deadline arming/cancellation are separate.
    pub fn set_repeating(&mut self, repeating: bool) {
        self.flags
            .set(ClientFlags::REPEAT, repeating);
    }

    /// Updates the click sequence without changing its timer or saved mouse event.
    pub fn set_click_pending(&mut self, flags: ClientFlags) {
        self.flags
            .remove(ClientFlags::DOUBLE_CLICK | ClientFlags::TRIPLE_CLICK);
        self.flags
            .insert(flags);
    }

    /// Consumes the one-shot forced-status request after redraw handling, leaving other redraw flags unchanged.
    pub fn clear_status_force(&mut self) {
        self.flags
            .remove(ClientFlags::STATUS_FORCE);
    }

    /// Commits the redraw output charge after the caller has restored terminal flags.
    pub fn finish_redraw(&mut self) -> usize {
        // Step 1: consume redraw requests after terminal flags have been restored.
        self.flags
            .remove(ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE);
        // Step 2: charge the output sampled at this same completion point.
        let output_len = self
            .tty()
            .output_len();
        self.set_redraw_charge(output_len);
        output_len
    }

    /// Commits the output length sampled after the aggregate has cleared redraw flags.
    fn set_redraw_charge(&mut self, bytes: usize) {
        self.redraw = bytes;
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

    /// Latches reply-budget rejection so future control reply lines are dropped;
    /// this does not itself empty queues or request exit.
    pub fn discard_control_output(&mut self) {
        self.flags
            .insert(ClientFlags::CONTROL_DISCARD);
    }

    /// Applies additions before removals so a bit in both masks is cleared.
    pub fn apply_flags(&mut self, set: ClientFlags, clear: ClientFlags) {
        self.flags
            .insert(set);
        self.flags
            .remove(clear);
    }

    /// Clears only the borrowed descriptor alias after resource handoff/close,
    /// never closing the resource table's independently owned descriptor.
    pub fn forget_fd(&mut self) {
        self.peer_identity
            .forget_fd();
    }

    /// Saved viewport origin in window cells, used only for the selected pan window, not terminal pixels.
    pub fn pan(&self) -> Point {
        self.input
            .pan()
    }

    /// Stores window-cell offsets; the caller clamps them and separately updates the terminal viewport/redraw.
    pub fn set_pan(&mut self, pan: Point) {
        self.input
            .set_pan(pan);
    }

    /// Enters `cmd_source_file_exec()`'s per-client nesting scope and reports the new depth.
    /// The caller checks the command's nesting limit first and retains the client through completion.
    pub fn enter_source_file(&mut self) -> usize {
        self.source_file_depth += 1;
        self.source_file_depth
    }

    /// Leaves one admitted nesting scope from `cmd_source_file_complete_cb()` after sourced commands finish.
    /// Reports the remaining depth; each completion must correspond to an earlier entry.
    ///
    /// # Panics
    /// Panics with overflow checks enabled if called at depth zero.
    pub fn leave_source_file(&mut self) -> usize {
        self.source_file_depth -= 1;
        self.source_file_depth
    }

    /// Copy of the saved mouse report for deferred double-click delivery; a fresh client has a default report.
    pub fn click_event(&self) -> MouseEvent {
        self.input
            .click_event()
    }

    /// Clicks continue only on the same button, region and pane.
    pub fn click_matches(&self, button: u32, location: MouseLocation, pane: Option<PaneId>) -> bool {
        self.input
            .click_matches(button, location, pane)
    }

    /// Saves the mouse report, region, pane and button for click-sequence
    /// matching and later synthetic double-click delivery. Returns the existing
    /// deadline-order token; the caller separately arms the click deadline.
    pub fn record_click(
        &mut self,
        event: MouseEvent,
        location: MouseLocation,
        pane: Option<PaneId>,
    ) -> Option<DeadlineDispatchOrder> {
        self.input
            .record_click(event, location, pane)
    }

    /// Repeat deadline's stable dispatch order, absent before accept-time setup; not its duration or armed state.
    pub fn repeat_deadline_order(&self) -> Option<DeadlineDispatchOrder> {
        self.input
            .repeat_deadline_order()
    }

    /// Saves the dispatched binding key for continuing-repeat checks without changing table selection or timers.
    pub fn record_key_binding(&mut self, key: Key) {
        self.input
            .record_key_binding(key);
    }

    fn last_key(&self) -> Key {
        self.input
            .last_key()
    }

    /// Whether loss is already admitted; recursive loss callbacks must not start teardown again.
    pub(super) fn teardown_started(&self) -> bool {
        self.peer_identity
            .teardown_started()
    }

    /// Port of `file_can_print()`: file stdout/stderr is available only to
    /// unattached, live, non-control clients; terminal/control output uses other sinks.
    pub fn can_print_file(&self) -> bool {
        !self
            .flags
            .intersects(ClientFlags::ATTACHED | ClientFlags::DEAD | ClientFlags::CONTROL)
    }

    /// Port of `server_client_set_path()`: caches the active pane's raw path
    /// and sends TTYC_SWD only when bytes change. Missing current pane/window
    /// produces no output; dispatch runs after the cache borrow ends.
    ///
    /// # Panics
    /// Panics on conflicting storage borrows or if a resolved current pane has no client owner.
    pub fn set_path(core: ClientBorrow<'_>, key: ClientKey) {
        let path = core.with_registry_and_clients_mut(|models, clients| {
            let window = clients.client_current_window(models, key)?;
            let pane = models.pane(window.active_key()?)?;
            let screens = core
                .mux()
                .screens()
                .borrow();
            let path = screens
                .get(pane.model_key())?
                .base()
                .path()
                .map_or(b"".as_slice(), |path| path.as_ref());
            let client = clients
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
            let client = clients
                .client_mut(key)
                .expect("path client disappeared");
            let path = client
                .path
                .insert(path);
            Some(build_c_string(|value| value.bytes(path)))
        });
        if let Some(path) = path {
            core.output()
                .send(key, TtyOutputCommand::Status(TtyCode::TTYC_SWD, path.as_bytes()));
        }
    }

    /// Selects the validated global default shell, falling back to `PATH_BSHELL` when invalid.
    pub fn default_shell(core: ClientBorrow<'_>) -> CString {
        let mut shell = core
            .options()
            .at(OptionOwner::GlobalSession)
            .string(b"default-shell");
        if !checkshell(&shell) {
            shell = PATH_BSHELL
                .to_bytes()
                .into();
        }
        build_c_string(|writer| writer.bytes(&shell))
    }

    /// Port of `server_client_control_flags()`: resolves named control flags
    /// and stores pause-after seconds as wrapping u32 milliseconds. A bare
    /// pause-after resets age to zero; unknown/invalid names return no bits.
    /// This parses the value without setting or clearing the returned flag.
    pub(super) fn control_flag(&mut self, name: &[u8]) -> ClientFlags {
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
        let Some(age) = scan_unsigned_prefix(value) else {
            return ClientFlags::empty();
        };
        // Wraps like C: pause-after is an external u_int, stored as milliseconds.
        self.pause_age = age.wrapping_mul(1000);
        ClientFlags::CONTROL_PAUSE_AFTER
    }
}

/// Executes one client's terminal output using live stores, without retaining root access or borrow guards.
#[derive(Clone, Copy)]
pub struct ClientOutput<'a> {
    clients: &'a ClientState,
    tty: &'a TtyState,
    deadlines: &'a DeadlineState,
    options: OptionView<'a>,
}

impl<'a> ClientOutput<'a> {
    /// Combines output stores and the global option view without sampling their values.
    pub(crate) fn new(
        clients: &'a ClientState,
        tty: &'a TtyState,
        deadlines: &'a DeadlineState,
        options: OptionView<'a>,
    ) -> Self {
        Self {
            clients,
            tty,
            deadlines,
            options,
        }
    }

    /// Sends a non-drawing command, committing client redraw before terminal deadlines.
    /// Returns zero for ordinary output, or the command's 0/1 acceptance or blockage result.
    ///
    /// # Panics
    /// Panics on an absent client, conflicting store borrow, missing required terminal description or
    /// deadline owner, or a command requesting target redraw outside the drawing path.
    pub fn send(self, key: ClientKey, command: TtyOutputCommand<'_>) -> i32 {
        let (result, target_redraw) = self.execute(key, command);
        assert!(target_redraw.is_none(), "only drawing commands request target redraw");
        result
    }

    /// Sends drawing output and commits client redraw and deadlines before returning target damage.
    /// The caller must apply that row/count range before selecting the next client.
    ///
    /// # Panics
    /// Panics on an absent client, conflicting store borrow, missing required terminal description or
    /// deadline owner. The caller must hold no client registry guard.
    pub fn send_drawing(
        self,
        key: ClientKey,
        command: ScreenOutputCommand<'_>,
        context: &DrawingContext,
    ) -> (i32, Option<(u32, u32)>) {
        self.execute(key, TtyOutputCommand::Command(command, context))
    }

    /// Samples output options, releases the output borrow, then commits effects in their original order.
    fn execute(self, key: ClientKey, command: TtyOutputCommand<'_>) -> (i32, Option<(u32, u32)>) {
        // Step 1: sample italics support before reading the live global default-terminal option.
        let has_italics = matches!(&command,
        TtyOutputCommand::Attributes(cell, _) | TtyOutputCommand::Cell(cell, _)
            if cell.attributes.contains(CellAttributes::ITALICS))
            || matches!(&command, TtyOutputCommand::Command(..) | TtyOutputCommand::DrawLine { .. });
        let has_italics = has_italics && {
            self.clients
                .assert_registry_unborrowed();
            let clients = self
                .clients
                .registry()
                .borrow();
            let client = clients
                .client(key)
                .expect("TTY client is not registered");
            client
                .tty()
                .term()
                .has(TtyCode::TTYC_SITM)
        };
        let default_terminal_is_screen = has_italics
            && self
                .options
                .with_string(b"default-terminal", |name| name == b"screen" || name.starts_with(b"screen-"));
        let options = TtyOutputOptions::resolve(default_terminal_is_screen);

        // Step 2: execute against disjoint client fields under one short output borrow.
        let (result, effects) = {
            let mut clients = self
                .clients
                .registry()
                .borrow_mut();
            let client = clients
                .client_mut(key)
                .expect("TTY client is not registered");
            let flags = client.flags;
            let name = client
                .peer_identity
                .name();
            let theme = client.theme;
            let (tty, written, discarded) = client
                .terminal
                .output_parts();
            let theme_colours = &client.theme_colours;
            let mut out = TtyOutputContext::new(
                self.tty,
                name,
                flags,
                theme,
                theme_colours,
                (written, discarded),
                options,
            );
            let result = tty.execute_output(&mut out, command);
            (result, out.effects())
        };

        // Step 3: release output fields before committing redraw, then the terminal deadline.
        let mut clients = self
            .clients
            .registry()
            .borrow_mut();
        let client = clients
            .client_mut(key)
            .expect("TTY client is not registered");
        if effects.redraw {
            client.request_redraw();
        }
        client
            .tty_mut()
            .apply_output_effects(self.deadlines, effects);
        (result, effects.target_redraw)
    }
}

use crate::kernel::key::Key;
use crate::kernel::key::MouseLocation;
use crate::platform::PATH_BSHELL;

use super::input::Input;
use super::{DetachMode, ExitReply};

#[cfg(test)]
mod tests {
    mod tty_output_effects {
        use crate::emulator::drawing_context::{DrawingContext, DrawingTarget, RedrawRoute};
        use crate::emulator::screen_output::{DrawingFlags, ScreenOutput, ScreenOutputCommand};
        use crate::emulator::test_support::input::PaneFixture;
        use crate::kernel::client_flags::ClientFlags;
        use crate::kernel::geometry::{Point, Rect, Size};
        use crate::runtime::DeadlineKind;
        use crate::tty::term::TermCaps;
        use crate::tty::test_support::Fixture;
        use crate::tty::{TtyFlags, TtyOutputCommand};
        use crate::ui::screen_dispatch::ScreenDispatch;
        use std::panic::{AssertUnwindSafe, catch_unwind};

        fn redraw_precedes_block_deadline() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = Fixture::new();
            let core = fixture.core();
            let clients = core.client_borrow();
            let key = fixture.client_key();
            let owner = fixture.with_registered_tty(|tty| {
                tty.set_size(
                    Size {
                        width: 1,
                        height: 1,
                    },
                    Size::default(),
                );
                tty.insert_flags(TtyFlags::BLOCK);
                tty.native()
                    .deadline_owner()
                    .unwrap()
            });
            clients
                .output()
                .send(key, TtyOutputCommand::Bytes(b"discarded"));

            // Step 1: stop at the real deadline commit, after the client redraw has been committed.
            let mux = core.mux_borrow();
            let deadlines = mux
                .deadlines()
                .records()
                .borrow();
            let result = catch_unwind(AssertUnwindSafe(|| {
                clients
                    .output()
                    .send(key, TtyOutputCommand::BlockExpired)
            }));
            assert!(result.is_err(), "the held deadline borrow must stop the commit");
            clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                assert!(
                    client
                        .flags()
                        .contains(ClientFlags::ALL_REDRAW)
                );
                assert_eq!(client.discarded(), 9);
            });
            assert!(!deadlines.is_armed(owner, DeadlineKind::TtyBlock));
            drop(deadlines);

            // Step 2: without the borrow conflict, the deadline is armed before the call returns.
            clients
                .output()
                .send(key, TtyOutputCommand::Bytes(b"x"));
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::BlockExpired),
                0
            );
            let deadlines = mux
                .deadlines()
                .records()
                .borrow();
            assert!(deadlines.is_armed(owner, DeadlineKind::TtyBlock));
        }

        fn pane_damage_precedes_return() {
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mux = core.mux_borrow();
            let client = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys()[0]);
            let mut context = DrawingContext::default();
            mux.screens()
                .with_pane(fixture.pane(), |screens| {
                    context.capture_drawing_state(screens.base());
                });
            context
                .flags_mut()
                .insert(DrawingFlags::WINDOW_BIGGER);
            context.set_redraw_route(Some(RedrawRoute::Pane));
            context.set_target(DrawingTarget::Pane {
                pane: fixture.pane(),
            });
            let window = mux.with_registry(|registry| {
                let pane = registry
                    .pane(fixture.pane())
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });
            mux.with_registry(|registry| {
                assert!(
                    registry
                        .window(window)
                        .unwrap()
                        .damage()
                        .is_empty()
                )
            });

            // Drawing commands request target damage, not the block-timer effects tested above.
            let (result, target_redraw) = core
                .client_borrow()
                .output()
                .send_drawing(client, ScreenOutputCommand::AlignmentTest, &context);
            if let Some((row, count)) = target_redraw {
                ScreenDispatch::new(core.ui_borrow()).redraw(&context, row, count);
            }
            assert_eq!(result, 0);
            mux.with_registry(|registry| {
                assert_eq!(
                    registry
                        .window(window)
                        .unwrap()
                        .damage(),
                    &[Rect {
                        origin: Point::default(),
                        size: Size {
                            width: 20,
                            height: 5
                        }
                    }]
                );
            });
            assert!(
                fixture
                    .tty_bytes(0)
                    .is_empty()
            );
        }

        fn request_and_block_results() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = Fixture::new();
            let core = fixture.core();
            let clients = core.client_borrow();
            let key = fixture.client_key();
            let mut term = Box::new(TermCaps::new(b"results", None));
            term.apply(b"Ms=M%p1%s;%p2%s;", false);
            fixture.with_registered_tty(|tty| {
                tty.install_term(term);
                tty.set_size(
                    Size {
                        width: 1,
                        height: 1,
                    },
                    Size::default(),
                );
            });
            for command in [TtyOutputCommand::RepeatRequests(31, true), TtyOutputCommand::ClipboardQuery] {
                assert_eq!(
                    clients
                        .output()
                        .send(key, command),
                    0
                );
            }
            fixture.with_registered_tty(|tty| tty.insert_flags(TtyFlags::STARTED));
            for (command, expected) in [
                (TtyOutputCommand::RepeatRequests(31, false), 1),
                (TtyOutputCommand::RepeatRequests(61, false), 0),
                (TtyOutputCommand::RepeatRequests(61, true), 1),
                (TtyOutputCommand::ClipboardQuery, 1),
                (TtyOutputCommand::ClipboardQuery, 0),
            ] {
                assert_eq!(
                    clients
                        .output()
                        .send(key, command),
                    expected
                );
            }
            assert_eq!(crate::tty::test_support::tty_bytes(core, key), b"M;?;");
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::Block),
                0
            );
            clients
                .output()
                .send(key, TtyOutputCommand::Bytes(b"123456789"));
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::Block),
                1
            );
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::Block),
                0
            );
            fixture.with_registered_tty(|tty| {
                assert!(
                    tty.flags()
                        .contains(TtyFlags::BLOCK)
                )
            });
        }

        #[test]
        fn client_output_commits_effects_in_order_and_preserves_results() {
            redraw_precedes_block_deadline();
            pane_damage_precedes_return();
            request_and_block_results();
        }
    }

    mod client_view_values {
        use super::super::Client;
        use crate::emulator::screen::{ProgressBar, ProgressBarState};
        use crate::kernel::colour::{Colour, ThemeColour};
        use crate::kernel::theme::ClientTheme;
        use crate::ui::client_view::ClientViewState;
        use bstr::{BStr, BString};

        #[test]
        fn default_matches_empty_client_terminal_values() {
            let client = Client::empty();

            assert_eq!(client.redraw, 0);
            assert_eq!(client.theme(), ClientTheme::THEME_UNKNOWN);
            assert_eq!(client.theme_colours(), &[Colour::Default; ThemeColour::COUNT]);
            assert_eq!(client.format_cycle_deadline_order(), None);
        }

        #[test]
        fn title_progress_and_theme_round_trip_without_output() {
            let mut client = Client::empty();
            let mut view = ClientViewState::default();

            assert_eq!(view.set_title(BString::from(b"title\xff")), BStr::new(b"title\xff"));
            assert_eq!(view.title(), Some(BStr::new(b"title\xff")));
            assert_eq!(view.set_title(BString::default()), BStr::new(b""));
            assert_eq!(view.title(), Some(BStr::new(b"")));
            view.clear_title();
            assert_eq!(view.title(), None);

            view.set_progress_bar(ProgressBar {
                state: ProgressBarState::PROGRESS_BAR_NORMAL,
                progress: 137,
            });
            assert_eq!(
                view.progress_bar()
                    .state,
                ProgressBarState::PROGRESS_BAR_NORMAL
            );
            assert_eq!(
                view.progress_bar()
                    .progress,
                137
            );

            client.set_theme(ClientTheme::THEME_DARK);
            client.set_theme_colours([Colour::Default; ThemeColour::COUNT]);
            client.set_theme_colour(ThemeColour::Blue, Colour::Unset);
            assert_eq!(client.theme(), ClientTheme::THEME_DARK);
            for colour in ThemeColour::ALL {
                assert_eq!(
                    client.theme_colours()[colour.index()],
                    if colour == ThemeColour::Blue {
                        Colour::Unset
                    } else {
                        Colour::Default
                    }
                );
            }
        }

        #[test]
        fn acknowledgement_checks_blocking_only_when_starting_without_charge() {
            let mut client = Client::empty();
            assert!(client.acknowledge_redraw(0));

            client.set_redraw_charge(9);
            assert!(!client.acknowledge_redraw(4));
            assert_eq!(client.redraw, 5);
            assert!(!client.acknowledge_redraw(5));
            assert_eq!(client.redraw, 0);
            assert!(client.acknowledge_redraw(1));

            client.set_redraw_charge(3);
            assert!(!client.acknowledge_redraw(usize::MAX));
            assert_eq!(client.redraw, 0);
            assert!(client.acknowledge_redraw(0));
        }
    }

    mod colour_escape {
        use super::super::{Client, Colour, ColourEscapeFacts, ThemeColour, TtyFlags};
        use crate::tty::features::{TerminalFeatures, tty_parse_features};
        use crate::tty::term::TermCaps;

        #[test]
        fn facts_keep_the_opened_term_gate_and_same_client_theme() {
            for (opened, has_term, features, rgb, colours_256) in [
                (false, false, b"".as_slice(), true, true),
                (false, true, b"", true, true),
                (true, false, b"", true, true),
                (true, true, b"", false, false),
                (true, true, b"256", false, true),
                (true, true, b"RGB", true, true),
            ] {
                let mut client = Client::empty();
                let mut theme_colours = [Colour::Default; ThemeColour::COUNT];
                theme_colours[ThemeColour::Green.index()] = Colour::Rgb(1, 2, 3);
                theme_colours[ThemeColour::Red.index()] = Colour::Unset;
                client.set_theme_colours(theme_colours);
                if has_term {
                    let mut term = Box::new(TermCaps::new(b"colour", None));
                    let mut enabled = TerminalFeatures::empty();
                    if !features.is_empty() {
                        tty_parse_features(features, b",", &mut enabled, None);
                    }
                    term.apply_features(enabled);
                    client
                        .tty_mut()
                        .install_term(term);
                }
                if opened {
                    client
                        .tty_mut()
                        .insert_flags(TtyFlags::OPENED);
                }
                for (colour, theme_colour) in [
                    (Colour::Theme(ThemeColour::Green), Some(Colour::Rgb(1, 2, 3))),
                    (Colour::Theme(ThemeColour::Red), Some(Colour::Unset)),
                    (Colour::Theme(ThemeColour::Black), Some(Colour::Default)),
                    (Colour::Rgb(4, 5, 6), None),
                    (Colour::Unset, None),
                ] {
                    assert_eq!(
                        client.colour_escape_facts(colour),
                        ColourEscapeFacts {
                            theme_colour,
                            rgb,
                            colours_256
                        },
                        "{opened} {has_term} {features:?} {colour:?}"
                    );
                }
                // These flags model capability selection, not a live terminal transport.
                client
                    .tty_mut()
                    .remove_flags(TtyFlags::OPENED);
            }
        }
    }

    mod identified_descriptors {
        use super::super::{Client, IdentifiedDescriptors};
        use crate::runtime::witness::Descriptor;
        use std::io::Read;
        use std::os::fd::AsRawFd;
        use std::os::unix::net::UnixStream;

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
        /// Given a borrowed terminal descriptor, when forgotten, then the resource owner still keeps it open.
        #[test]
        fn forgetting_the_terminal_descriptor_does_not_close_its_owner() {
            // Given
            let (terminal, mut peer) = UnixStream::pair().unwrap();
            peer.set_nonblocking(true)
                .unwrap();
            let mut client = Client::empty();
            client
                .peer_identity
                .set_fd(terminal.as_raw_fd());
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

        /// Given a client that dies before identify completes, when dropped, then both pending descriptors close.
        #[test]
        fn dropping_a_client_closes_both_pending_descriptors() {
            // Given
            let mut client = Client::empty();
            let (stdin, mut stdin_peer) = UnixStream::pair().unwrap();
            let (stdout, mut stdout_peer) = UnixStream::pair().unwrap();
            client
                .identified()
                .replace_stdin(Some(Descriptor::owned(stdin.into())));
            client
                .identified()
                .replace_stdout(Some(Descriptor::owned(stdout.into())));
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

    mod peer_identity {
        use super::super::{DetachMode, ExitReply, PeerIdentity};
        use crate::runtime::DeadlineDispatchOrder;
        use crate::runtime::witness::Descriptor;
        use bstr::{BStr, BString};
        use jiff::Timestamp;
        use nix::unistd::Pid;
        use std::io::Read;
        use std::os::fd::AsRawFd;
        use std::os::unix::net::UnixStream;

        #[test]
        fn new_matches_unidentified_connection_defaults() {
            let mut identity = PeerIdentity::new();
            assert_eq!(identity.assigned_name(), None);
            assert_eq!(identity.name(), b"");
            assert_eq!(identity.peer_id(), None);
            assert!(
                identity
                    .peer_sender()
                    .is_none()
            );
            assert_eq!(identity.peer_uid(), u32::MAX);
            assert_eq!(identity.peer_gid(), u32::MAX);
            assert_eq!(identity.user(), None);
            assert_eq!(identity.pid(), Pid::from_raw(0));
            assert_eq!(identity.fd(), Some(0));
            assert_eq!(identity.creation_time(), Timestamp::UNIX_EPOCH);
            assert_eq!(
                identity.exit_reply(),
                &ExitReply::Exit {
                    status: 0,
                    message: None
                }
            );
            assert_eq!(identity.exit_deadline_order(), None);
            assert!(!identity.teardown_started());
            assert!(
                !identity
                    .identified()
                    .has_stdin()
            );
            assert!(
                !identity
                    .identified()
                    .has_stdout()
            );
            assert!(
                identity
                    .take_peer()
                    .is_none()
            );
            assert!(
                identity
                    .take_peer()
                    .is_none()
            );
        }

        #[test]
        fn identity_and_exit_state_round_trip_raw_bytes() {
            let mut identity = PeerIdentity::new();
            identity.set_pid(Pid::from_raw(42));
            identity.identify_name(None);
            assert_eq!(identity.name(), b"client-42");
            identity.identify_name(Some(BString::from(b"name-\xff")));
            assert_eq!(identity.assigned_name(), Some(BStr::new(b"name-\xff")));
            identity.identify_name(Some(BString::default()));
            assert_eq!(identity.assigned_name(), Some(BStr::new(b"")));
            identity.set_peer_uid(123);
            identity.set_peer_gid(456);
            assert_eq!(identity.peer_uid(), 123);
            assert_eq!(identity.peer_gid(), 456);
            assert_eq!(identity.remember_user(BString::from(b"user-\xfe")), BStr::new(b"user-\xfe"));
            assert_eq!(identity.user(), Some(BStr::new(b"user-\xfe")));
            let time = Timestamp::new(123, 456_000).unwrap();
            identity.set_creation_time(time);
            assert_eq!(identity.creation_time(), time);
            let order = DeadlineDispatchOrder::new(7).unwrap();
            identity.set_exit_deadline_order(order);
            assert_eq!(identity.exit_deadline_order(), Some(order));
            identity
                .exit_reply_mut()
                .set_status(7);
            identity
                .exit_reply_mut()
                .set_message(BString::default());
            assert_eq!(
                identity.exit_reply(),
                &ExitReply::Exit {
                    status: 7,
                    message: Some(BString::default())
                }
            );
            *identity.exit_reply_mut() = ExitReply::Shutdown;
            assert_eq!(identity.exit_reply(), &ExitReply::Shutdown);
            *identity.exit_reply_mut() = ExitReply::Detach {
                mode: DetachMode::KillParent,
                session: BString::from(b"session-\xff"),
            };
            identity
                .exit_reply_mut()
                .set_message(BString::default());
            assert_eq!(
                identity.exit_reply(),
                &ExitReply::Detach {
                    mode: DetachMode::KillParent,
                    session: BString::from(b"session-\xff")
                }
            );
            identity
                .exit_reply_mut()
                .release_bytes();
            let released = ExitReply::Detach {
                mode: DetachMode::KillParent,
                session: BString::default(),
            };
            assert_eq!(identity.exit_reply(), &released);
            identity
                .exit_reply_mut()
                .set_status(7);
            assert_eq!(identity.exit_reply(), &released);
            identity.set_teardown_started();
            assert!(identity.teardown_started());
        }

        #[test]
        fn take_identified_empties_both_slots_without_closing_the_taken_owners() {
            let mut identity = PeerIdentity::new();
            let (stdin, mut stdin_peer) = UnixStream::pair().unwrap();
            let (stdout, mut stdout_peer) = UnixStream::pair().unwrap();
            stdin_peer
                .set_nonblocking(true)
                .unwrap();
            stdout_peer
                .set_nonblocking(true)
                .unwrap();
            let stdin_fd = stdin.as_raw_fd();
            let stdout_fd = stdout.as_raw_fd();
            identity
                .identified()
                .replace_stdin(Some(Descriptor::owned(stdin.into())));
            identity
                .identified()
                .replace_stdout(Some(Descriptor::owned(stdout.into())));
            let (stdin, stdout) = identity.take_identified();
            assert!(
                !identity
                    .identified()
                    .has_stdin()
            );
            assert!(
                !identity
                    .identified()
                    .has_stdout()
            );
            let (empty_stdin, empty_stdout) = identity.take_identified();
            assert!(empty_stdin.is_none() && empty_stdout.is_none());
            let stdin = stdin
                .unwrap()
                .release_ownership();
            let stdout = stdout
                .unwrap()
                .release_ownership();
            assert_eq!(stdin.as_raw_fd(), stdin_fd);
            assert_eq!(stdout.as_raw_fd(), stdout_fd);
            assert_eq!(
                stdin_peer
                    .read(&mut [0])
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::WouldBlock
            );
            assert_eq!(
                stdout_peer
                    .read(&mut [0])
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::WouldBlock
            );
            drop(stdin);
            assert_eq!(
                stdin_peer
                    .read(&mut [0])
                    .unwrap(),
                0
            );
            assert_eq!(
                stdout_peer
                    .read(&mut [0])
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::WouldBlock
            );
            drop(stdout);
            assert_eq!(
                stdout_peer
                    .read(&mut [0])
                    .unwrap(),
                0
            );
        }
    }

    use super::*;
    use crate::app::core::CoreState;
    use crate::app::test_support::connect_client;
    use crate::client::file::{ClientFiles, FileScope};
    use crate::client::test_support;
    use crate::client::{ClientView, KeyEvent};
    use crate::command::interaction::key_dispatch::server_client_handle_key;
    use crate::control::ControlClients;
    use crate::kernel::DeferredFree;
    use crate::language::CmdList;
    use crate::runtime::witness::Descriptor;
    use crate::server::ServerActions;
    use crate::ui::prompt::Prompt;
    use soma_tmux_ipc::MessageType;
    use std::rc::Rc;
    use test_support::register_test_client;

    mod visible_flags {
        use crate::client::test_support;
        use crate::kernel::client_flags::ClientFlags;

        /// Given only internal flags, when rendered for users, then no label or separator is emitted.
        #[test]
        fn internal_flags_produce_an_empty_description() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let key = test_support::register_test_client_with_flags(&core, b"flags", ClientFlags::EXIT);
            // When
            let flags = core
                .client_borrow()
                .with_clients(|clients| {
                    clients
                        .client(key)
                        .unwrap()
                        .flags_text()
                });
            // Then
            assert_eq!(flags, b"", "internal flags leaked: {flags:?}");
        }
    }

    #[test]
    fn user_visible_client_flags_keep_tmux_order_and_spelling() {
        let core = crate::app::core::test_support::test_core();
        let initial = ClientFlags::ATTACHED
            | ClientFlags::CONTROL
            | ClientFlags::CONTROL_PAUSE_AFTER
            | ClientFlags::READ_ONLY
            | ClientFlags::UTF8;
        let key = test_support::register_test_client_with_flags(&core, b"flags", initial);
        let flags = core
            .client_borrow()
            .with_clients_mut(|clients| {
                let client = clients
                    .client_mut(key)
                    .unwrap();
                client.control_flag(b"pause-after=12");
                client.flags_text()
            });
        assert_eq!(flags, b"attached,control-mode,pause-after=12,read-only,UTF-8");
    }

    #[test]
    fn control_pause_after_keeps_sscanf_prefix_and_millisecond_rules() {
        let mut client = Client::empty();

        assert_eq!(client.control_flag(b"pause-after=12ms"), ClientFlags::CONTROL_PAUSE_AFTER);
        assert_eq!(client.pause_age(), 12_000);
        assert_eq!(client.control_flag(b"pause-after"), ClientFlags::CONTROL_PAUSE_AFTER);
        assert_eq!(client.pause_age(), 0);
    }

    #[test]
    fn pause_age_is_independent_of_protocol_state() {
        let core = crate::app::core::test_support::test_core();
        let store = core
            .control_borrow()
            .store();
        let key = register_test_client(&core, b"pause-age");
        let client = ClientView::new(core.client_borrow(), key);
        client.update(|client| client.pause_age = 12_000);
        assert_eq!(client.read(Client::pause_age), 12_000);
        assert!(!store.contains(key));
        store.install(key, Box::default());
        assert_eq!(client.read(Client::pause_age), 12_000);
        client.update(|client| client.pause_age = u32::MAX);
        assert!(store.contains(key));
        drop(
            store
                .take(key)
                .unwrap(),
        );
        assert_eq!(client.read(Client::pause_age), u32::MAX);
        client.update(|client| client.pause_age = 0);
        assert_eq!(client.read(Client::pause_age), 0);
        assert!(!store.contains(key));
    }

    #[test]
    fn client_flags_keep_wire_bits_and_unknown_bits() {
        assert_eq!(ClientFlags::TERMINAL.bits(), 0x1);
        assert_eq!(ClientFlags::REDRAW_SCROLLBARS.bits(), 0x80000000);
        assert_eq!(ClientFlags::NO_DETACH_ON_DESTROY.bits(), 0x8000000000);
        assert_eq!(ClientFlags::from_bits_retain(u64::MAX).bits(), u64::MAX);
    }

    mod owner_teardown {
        use super::*;
        use crate::ui::prompt::options::PromptOptions;
        use std::cell::RefCell;
        use std::io::{ErrorKind, Read};
        use std::os::unix::net::UnixStream;

        /// Given live control/identify descriptors, a registered term and a leased key table,
        /// when deferred removal releases the owner, then all are released before the prompt callback can reenter.
        #[test]
        fn dropping_a_client_owner_releases_control_descriptors_term_and_key_table_before_prompt() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let root = crate::app::core::test_support::test_core();
            let core = root.shared_state();
            let clients = core.client_borrow();
            let mux = core.mux_borrow();
            let globals = mux.globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"extended-keys").unwrap(), None);
            let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
            let (socket, _peer) = UnixStream::pair().unwrap();
            let key = connect_client(&core, &mut driver, socket.into());
            let client = ClientView::new(clients, key);
            client.update(|client| {
                let peer = client
                    .peer_identity
                    .take_peer()
                    .expect("accepted client missing peer");
                assert_eq!(client.peer_id(), None);
                assert!(
                    client
                        .peer_identity
                        .take_peer()
                        .is_none()
                );
                let id = peer.id();
                client
                    .peer_identity
                    .set_peer(peer);
                assert_eq!(client.peer_id(), Some(id));
            });
            let log = Rc::new(RefCell::new(Vec::new()));

            let mut probes = Vec::new();
            for _ in 0..2 {
                let (stdin, stdin_peer) = UnixStream::pair().unwrap();
                let (stdout, stdout_peer) = UnixStream::pair().unwrap();
                client.update(|client| {
                    client
                        .identified()
                        .replace_stdin(Some(Descriptor::owned(stdin.into())));
                    client
                        .identified()
                        .replace_stdout(Some(Descriptor::owned(stdout.into())));
                });
                probes.extend([stdin_peer, stdout_peer]);
                if probes.len() == 2 {
                    ControlClients::new(core.control_borrow())
                        .context(key)
                        .start();
                }
            }
            for probe in &mut probes {
                probe
                    .set_nonblocking(true)
                    .unwrap();
                assert_eq!(
                    probe
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
                );
            }
            let term = crate::server::client_terminal::create_term(
                core.server_borrow(),
                key,
                b"owner-drop",
                &[BString::from(b"clear=clear"), BString::from(b"cup=cursor")],
            )
            .unwrap();
            let term_id = term
                .term_id()
                .unwrap();
            client.update(|client| {
                client
                    .tty_mut()
                    .install_term(term)
            });
            let commands = Rc::new(CmdList::new(
                clients
                    .queue()
                    .list_groups(),
                mux.widths(),
            ));
            let command_lease = Rc::downgrade(&commands);
            clients
                .bindings()
                .add(
                    core.format_borrow()
                        .characters(),
                    b"owner-drop",
                    Key::from_char('x'),
                    None,
                    false,
                    Some(commands.clone()),
                );
            client.set_key_table(Some(b"owner-drop"));

            let callback_core = core.clone();
            let callback_log = Rc::clone(&log);
            // A bare owner drop runs no prompt `on_free`; the prompt's capture release marks its drop.
            let callbacks = crate::app::test_support::prompt_release_witness(move || {
                assert!(
                    callback_core
                        .client_borrow()
                        .with_clients(|clients| {
                            clients
                                .client(key)
                                .is_none()
                        })
                );
                callback_core
                    .mux_borrow()
                    .with_registry(|_| ());
                // These are observations at the callback boundary, not FD close callbacks:
                // no total order between the preceding releases is inferred from this log.
                for (probe, name) in probes
                    .iter_mut()
                    .zip([
                        "control stdin closed",
                        "control stdout closed",
                        "identified stdin closed",
                        "identified stdout closed",
                    ])
                {
                    assert_eq!(
                        probe
                            .read(&mut [0])
                            .unwrap(),
                        0,
                        "{name}"
                    );
                    callback_log
                        .borrow_mut()
                        .push(name);
                }
                let tty = callback_core
                    .client_borrow()
                    .tty();
                assert!(
                    !tty.terms_newest_first()
                        .contains(&term_id)
                );
                callback_log
                    .borrow_mut()
                    .push("term unregistered");
                assert_eq!(Rc::strong_count(&commands), 1, "client retained its key table");
                callback_log
                    .borrow_mut()
                    .push("key table released");
                callback_log
                    .borrow_mut()
                    .push("prompt capture released");
            });
            let prompt = Prompt::new(
                core.ui_borrow()
                    .prompt(),
                PromptOptions {
                    continuation: Some(callbacks),
                    ..PromptOptions::default()
                },
            );
            core.ui_borrow()
                .with_client_view_mut(key, |view| view.install_prompt(prompt))
                .unwrap();
            clients.with_clients_mut(|clients| {
                assert!(clients.detach_client(key));
            });
            client.release();
            assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
            // Removing a table resets active clients only; the detached owner keeps its last lease.
            crate::client::remove_key_table(clients, b"owner-drop");
            assert_eq!(command_lease.strong_count(), 2, "detached owner did not retain its binding");
            assert!(
                clients
                    .tty()
                    .terms_newest_first()
                    .contains(&term_id)
            );
            assert!(
                log.borrow()
                    .is_empty()
            );

            driver.dispatch_deferred_frees();

            assert_eq!(
                *log.borrow(),
                [
                    "control stdin closed",
                    "control stdout closed",
                    "identified stdin closed",
                    "identified stdout closed",
                    "term unregistered",
                    "key table released",
                    "prompt capture released",
                ]
            );
        }

        /// Given an installed control slot and pending identified descriptors, when the client drops
        /// directly, then both descriptors close; no per-state Drop witness exposes their relative order.
        #[test]
        fn dropping_a_client_with_an_installed_control_slot_closes_identified_descriptors() {
            let mut client = Client::empty();
            let core = crate::app::core::test_support::test_core();
            let key = register_test_client(&core, b"control-slot");
            let store = core
                .control_borrow()
                .store();
            store.install(key, Box::default());
            assert!(store.contains(key));
            let (stdin, stdin_peer) = UnixStream::pair().unwrap();
            let (stdout, stdout_peer) = UnixStream::pair().unwrap();
            client
                .identified()
                .replace_stdin(Some(Descriptor::owned(stdin.into())));
            client
                .identified()
                .replace_stdout(Some(Descriptor::owned(stdout.into())));
            let mut probes = [stdin_peer, stdout_peer];
            for probe in &mut probes {
                probe
                    .set_nonblocking(true)
                    .unwrap();
                assert_eq!(
                    probe
                        .read(&mut [0])
                        .unwrap_err()
                        .kind(),
                    ErrorKind::WouldBlock
                );
            }

            drop(store.take(key));
            drop(client);

            // EOF proves ownership was released, not that state dropped before each descriptor.
            for probe in &mut probes {
                assert_eq!(
                    probe
                        .read(&mut [0])
                        .unwrap(),
                    0
                );
            }
        }

        /// Given an unpinned retained owner with a prompt, when deferred free runs,
        /// then owner callbacks run after removal with both registries and command state borrowable.
        #[test]
        fn deferred_free_drops_the_owner_outside_registry_and_command_guards() {
            let core = crate::app::core::test_support::test_core();
            let key = register_test_client(&core, b"deferred-drop");
            let log = Rc::new(RefCell::new(Vec::new()));
            let callback_core = core.shared_state();
            let callback_log = Rc::clone(&log);
            // A bare owner drop runs no prompt `on_free`; the prompt's capture release marks its drop.
            let callbacks = crate::app::test_support::prompt_release_witness(move || {
                assert!(
                    callback_core
                        .client_borrow()
                        .with_clients(|clients| {
                            clients
                                .client(key)
                                .is_none()
                        })
                );
                callback_core
                    .mux_borrow()
                    .with_registry(|_| ());
                let _ = callback_core
                    .command_borrow()
                    .command_state();
                assert_eq!(
                    callback_core
                        .ui_borrow()
                        .with_client_view(key, |_| ()),
                    None,
                    "view removed before drop"
                );
                callback_log
                    .borrow_mut()
                    .push("owner prompt capture released");
            });
            let ui = core.ui_borrow();
            let prompt = Prompt::new(
                ui.prompt(),
                PromptOptions {
                    continuation: Some(callbacks),
                    ..PromptOptions::default()
                },
            );
            ui.with_client_view_mut(key, |view| view.install_prompt(prompt))
                .unwrap();
            core.client_borrow()
                .with_clients_mut(|clients| assert!(clients.detach_client(key)));
            ClientView::new(core.client_borrow(), key).release();
            let mut cutoff = core.deferred_free_turn_cutoff(64);
            assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
            assert!(
                log.borrow()
                    .is_empty()
            );

            crate::server::client_lifecycle::free_deferred(core.server_borrow(), key);

            assert_eq!(*log.borrow(), ["owner prompt capture released"]);
            assert!(
                ui.views()
                    .take(key)
                    .is_none(),
                "companion can only be taken once"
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
                    core.client_borrow()
                        .with_clients(|clients| {
                            let client = clients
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
            assert_eq!(
                ServerActions::new(core.server_borrow()).attached_client_count(),
                0,
                "detached client contributed"
            );
        }

        /// Given attached, unattached and stale sessions, when counted, then only a live attachment contributes.
        #[test]
        fn unattached_and_stale_sessions_do_not_count() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = test_support::session(&core, b"count");
            let attached = crate::control::test_support::queued_client(&core);
            let unattached = crate::control::test_support::queued_client(&core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(attached)
                        .unwrap()
                        .session = Some(session);
                    let client = clients
                        .client_mut(unattached)
                        .unwrap();
                    client.session = Some(session);
                    client
                        .flags
                        .insert(ClientFlags::UNATTACHED);
                });

            // When / Then
            assert_eq!(
                ServerActions::new(core.server_borrow()).attached_client_count(),
                1,
                "unattached client contributed"
            );
            core.mux_borrow()
                .with_registry_mut(|registry| registry.remove_session(session))
                .unwrap();
            assert_eq!(
                ServerActions::new(core.server_borrow()).attached_client_count(),
                0,
                "stale session contributed"
            );
        }
    }

    mod key_activity {
        use super::*;
        use crate::command::queue::cmdq_next;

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
            ClientView::new(core.client_borrow(), key).update(|client| client.touch_activity(previous));
            let event = KeyEvent {
                key: Key::MOUSE,
                ..KeyEvent::default()
            };
            server_client_handle_key(core.command_borrow(), key, event, None).unwrap();

            // When
            assert_eq!(cmdq_next(core.command_borrow(), Some(key), &mut driver.io_context()), 1);

            // Then
            ClientView::new(core.client_borrow(), key).read(|client| {
                assert_eq!(
                    client
                        .input
                        .last_activity_time()
                        .as_second(),
                    previous.as_second(),
                    "previous seconds changed"
                );
                assert_eq!(
                    client
                        .input
                        .last_activity_time()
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

        /// Output accounting belongs to the terminal; redraw acknowledgements consume only the client charge.
        #[test]
        fn output_charge_and_acknowledgements_keep_component_state_separate() {
            let core = crate::app::core::test_support::test_core();
            let key = register_test_client(&core, b"output-\xff");
            let view = ClientView::new(core.client_borrow(), key);
            view.update(|client| {
                client.mark_attached(true);
                client.request_redraw_of(
                    ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE,
                );
            });

            assert_eq!(
                core.client_borrow()
                    .output()
                    .send(key, TtyOutputCommand::Bytes(b"a\0\xffbc")),
                0
            );

            view.update(|client| {
                assert_eq!((client.written(), client.discarded()), (5, 0));
                assert_eq!(client.finish_redraw(), 5);
                assert_eq!(client.flags(), ClientFlags::ATTACHED);
                assert!(!client.acknowledge_redraw(2));
                assert!(!client.acknowledge_redraw(3));
                assert!(client.acknowledge_redraw(0));
                assert_eq!((client.written(), client.discarded()), (5, 0));
                assert_eq!(
                    client
                        .tty()
                        .output_len(),
                    5
                );
                assert_eq!(client.finish_redraw(), 5);
                assert!(!client.acknowledge_redraw(usize::MAX));
                assert!(client.acknowledge_redraw(1));
            });
        }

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

        /// Reads one completely flushed peer frame without depending on UTF-8 or C-string decoding.
        fn read_exit_frame(peer: &mut std::os::unix::net::UnixStream) -> (u32, Vec<u8>) {
            use std::io::Read;

            let mut header = [0; soma_tmux_ipc::WIRE_HEADER_LEN];
            peer.read_exact(&mut header)
                .unwrap();
            let message_type = u32::from_ne_bytes(
                header[..4]
                    .try_into()
                    .unwrap(),
            );
            let length = u32::from_ne_bytes(
                header[4..8]
                    .try_into()
                    .unwrap(),
            ) as usize;
            assert!(length >= header.len());
            let mut payload = vec![0; length - header.len()];
            peer.read_exact(&mut payload)
                .unwrap();
            (message_type, payload)
        }

        /// The deferred lock command reaches the peer with exactly one NUL after terminal suspension.
        #[test]
        fn lock_frame_terminates_the_deferred_command_once() {
            use crate::platform::pty::open_pty;
            use crate::server::client_loop::server_client_loop;
            use std::os::unix::net::UnixStream;

            crate::app::driver::run_role(|| async {
                let root = crate::app::core::test_support::test_core();
                let core = root.shared_state();
                crate::command::test_support::initialize_options(&core);
                let session = test_support::session(&core, b"lock");
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        let session = registry
                            .session_mut(session)
                            .unwrap();
                        session
                            .options_mut()
                            .set_string(b"lock-command", b"vlock", false);
                    });
                let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = connect_client(&core, &mut driver, socket.into());
                let view = ClientView::new(core.client_borrow(), key);
                view.update(Client::request_exit);
                let (_master, slave) = open_pty(None, None)
                    .unwrap()
                    .into_parts();
                test_support::identify_terminal(&core, &mut driver, key, slave);
                view.update(|client| {
                    client.apply_flags(ClientFlags::empty(), ClientFlags::EXIT);
                    client.commit_attachment(None, Some(session));
                    client
                        .tty_mut()
                        .insert_flags(TtyFlags::STARTED);
                });
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                ServerActions::new(core.server_borrow()).lock_client(key);
                server_client_loop(core.server_borrow(), &mut driver.io_context());

                assert!(view.read(|client| {
                    client
                        .flags()
                        .contains(ClientFlags::SUSPENDED)
                }));
                tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_LOCK), b"vlock\0".to_vec()));
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Exec sends the command followed by the selected default shell as two literal wire strings.
        #[test]
        fn exec_frame_preserves_command_and_default_shell() {
            use std::os::unix::net::UnixStream;

            crate::app::driver::run_role(|| async {
                let root = crate::app::core::test_support::test_core();
                let core = root.shared_state();
                crate::command::test_support::initialize_options(&core);
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"default-shell", b"/bin/sh", false);
                let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = connect_client(&core, &mut driver, socket.into());
                let view = ClientView::new(core.client_borrow(), key);
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                view.exec(b"cmd");

                tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    read_exit_frame(&mut peer),
                    (u32::from(MessageType::MSG_EXEC), b"cmd\0/bin/sh\0".to_vec())
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given named flags and retained high bits, when committed, then the peer receives all eight bytes.
        #[test]
        fn flags_frame_contains_the_committed_bits() {
            use std::os::unix::net::UnixStream;

            crate::app::driver::run_role(|| async {
                // Given
                let root = crate::app::core::test_support::test_core();
                let core = root.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = connect_client(&core, &mut driver, socket.into());
                let view = ClientView::new(core.client_borrow(), key);
                view.update(|client| {
                    client.apply_flags(
                        ClientFlags::from_bits_retain(1 << 63) | ClientFlags::UTF8,
                        ClientFlags::empty(),
                    );
                });
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                // When
                crate::server::client_flags::set_flags(core.server_borrow(), key, b"read-only,ignore-size");
                tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                let expected = (1_u64 << 63 | 0x38800)
                    .to_ne_bytes()
                    .to_vec();
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_FLAGS), expected));
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a connected client, when attachment is acknowledged, then MSG_READY has no payload.
        #[test]
        fn ready_frame_has_no_payload() {
            use std::os::unix::net::UnixStream;

            crate::app::driver::run_role(|| async {
                // Given
                let root = crate::app::core::test_support::test_core();
                let core = root.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = connect_client(&core, &mut driver, socket.into());
                let view = ClientView::new(core.client_borrow(), key);
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                // When
                view.send_ready()
                    .unwrap();
                tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_READY), Vec::new()));
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given an identified terminal, when suspended then closed, then both notifications are empty frames.
        #[test]
        fn terminal_suspend_and_close_send_empty_frames() {
            use crate::platform::pty::open_pty;
            use crate::server::client_loop::server_client_loop;
            use std::os::unix::net::UnixStream;

            crate::app::driver::run_role(|| async {
                // Given
                let root = crate::app::core::test_support::test_core();
                let core = root.shared_state();
                crate::command::test_support::initialize_options(&core);
                let session = test_support::session(&core, b"suspend");
                let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = connect_client(&core, &mut driver, socket.into());
                let view = ClientView::new(core.client_borrow(), key);
                view.update(Client::request_exit);
                let (_master, slave) = open_pty(None, None)
                    .unwrap()
                    .into_parts();
                test_support::identify_terminal(&core, &mut driver, key, slave);
                view.update(|client| {
                    client.apply_flags(ClientFlags::empty(), ClientFlags::EXIT);
                    client.commit_attachment(None, Some(session));
                    client
                        .tty_mut()
                        .insert_flags(TtyFlags::STARTED);
                });
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                // When
                ServerActions::new(core.server_borrow()).suspend_client(key);
                server_client_loop(core.server_borrow(), &mut driver.io_context());
                tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_SUSPEND), Vec::new()));

                // When
                crate::server::client_terminal::close(core.server_borrow(), key);
                server_client_loop(core.server_borrow(), &mut driver.io_context());
                tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_EXITED), Vec::new()));
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a plain detach request, when output is drained, then the session name is sent without UTF-8 conversion.
        #[test]
        fn detach_frame_preserves_the_raw_session_name() {
            use std::os::unix::net::UnixStream;

            crate::app::driver::run_role(|| async {
                // Given
                let root = crate::app::core::test_support::test_core();
                let core = root.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = connect_client(&core, &mut driver, socket.into());
                let view = ClientView::new(core.client_borrow(), key);
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();
                view.update(|client| client.request_detach(DetachMode::Detach, BString::from(b"session-\xfe")));

                // When
                crate::server::client_loop::check_exit(core.server_borrow(), key, false);
                tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                assert_eq!(
                    read_exit_frame(&mut peer),
                    (u32::from(MessageType::MSG_DETACH), b"session-\xfe\0".to_vec())
                );
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// A write to remote stdout keeps the explicit path tail, even though fd already selects stdout.
        #[test]
        fn write_stdout_open_frame_includes_the_literal_path() {
            use std::os::unix::net::UnixStream;

            crate::app::driver::run_role(|| async {
                // Given
                let root = crate::app::core::test_support::test_core();
                let core = root.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = connect_client(&core, &mut driver, socket.into());
                let view = ClientView::new(core.client_borrow(), key);
                assert!(!view.read(|client| {
                    client
                        .flags()
                        .intersects(ClientFlags::ATTACHED | ClientFlags::CONTROL)
                }));
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                // When
                ClientFiles::new(core.client_borrow()).write(
                    Some(key),
                    b"-",
                    rustix::fs::OFlags::APPEND,
                    b"raw\0\xff",
                    false,
                );
                tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                let (kind, payload) = read_exit_frame(&mut peer);
                let mut expected = [3_i32.to_ne_bytes(), 1_i32.to_ne_bytes(), 0x400_i32.to_ne_bytes()].concat();
                expected.extend_from_slice(b"-\0");
                assert_eq!(kind, u32::from(MessageType::MSG_WRITE_OPEN));
                assert_eq!(payload, expected);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Persistent stdout opens omit the path entirely, unlike writes to the literal path `-`.
        #[test]
        fn print_stdout_open_frame_has_no_path_tail() {
            use crate::client::file::FileOutput;
            use std::os::unix::net::UnixStream;

            crate::app::driver::run_role(|| async {
                // Given
                let root = crate::app::core::test_support::test_core();
                let core = root.shared_state();
                let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = connect_client(&core, &mut driver, socket.into());
                let view = ClientView::new(core.client_borrow(), key);
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                // When
                ClientFiles::new(core.client_borrow()).print_file_bytes(key, FileOutput::Stdout, b"raw\0\xff");
                tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                let expected = [1_i32.to_ne_bytes(), 1_i32.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_WRITE_OPEN), expected));
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given undrained control and file output, when exit is repeated then forced,
        /// then its deadline is unchanged, each exit kind keeps raw wire bytes, and loss clears the reason later.
        #[test]
        fn forced_exit_bypasses_control_and_file_drain_without_rearming_or_consuming_the_reason() {
            use crate::ui::prompt::options::PromptOptions;
            use crate::ui::prompt::{PromptContinuation, PromptResult, continuation::probe::PromptProbe};
            use std::cell::RefCell;
            use std::os::unix::net::UnixStream;

            crate::app::driver::run_role(|| async {
                let root = crate::app::core::test_support::test_core();
                let core = root.shared_state();
                let clients = core.client_borrow();
                let control = core.control_borrow();
                let controls = ControlClients::new(control);
                let store = control.store();
                let globals = core
                    .mux_borrow()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(crate::config::options::OptionDef::find(b"extended-keys").unwrap(), None);
                let mut driver = crate::app::driver::RoleDriver::start(root).unwrap();
                for expected in [
                    ExitReply::Exit {
                        status: 7,
                        message: Some(BString::from(b"reason-\xff")),
                    },
                    ExitReply::Detach {
                        mode: DetachMode::KillParent,
                        session: BString::from(b"session-\xfe"),
                    },
                    ExitReply::Shutdown,
                ] {
                    let (socket, mut peer) = UnixStream::pair().unwrap();
                    peer.set_nonblocking(true)
                        .unwrap();
                    let key = connect_client(&core, &mut driver, socket.into());
                    let view = ClientView::new(clients, key);
                    let peer_id = view
                        .read(Client::peer_id)
                        .unwrap();
                    ClientFiles::new(clients).write(
                        Some(key),
                        b"/pending-exit",
                        rustix::fs::OFlags::TRUNC,
                        b"file bytes\xff",
                        false,
                    );
                    let file = ClientFiles::new(clients).keys(FileScope::Client(key))[0];
                    assert_eq!(ClientFiles::new(clients).pending_bytes(file), 11);
                    tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                        .await
                        .unwrap()
                        .unwrap();
                    assert_eq!(read_exit_frame(&mut peer).0, u32::from(MessageType::MSG_WRITE_OPEN));
                    let (control_stdout, _control_peer) = UnixStream::pair().unwrap();
                    view.update(|client| {
                        client
                            .identified()
                            .replace_stdout(Some(Descriptor::owned(control_stdout.into())));
                        client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                        client.set_exit_status(7);
                        client.exit_with_message(BString::from(b"reason-\xff"));
                        match &expected {
                            ExitReply::Exit {
                                ..
                            } => {}
                            ExitReply::Detach {
                                mode,
                                session,
                            } => {
                                client.request_detach(*mode, session.clone());
                            }
                            ExitReply::Shutdown => client.request_shutdown_exit(),
                        }
                    });
                    controls
                        .context(key)
                        .start();
                    controls
                        .context(key)
                        .write_fmt(|line| line.bytes(b"control bytes\xff"));
                    assert!(
                        !store
                            .state(key)
                            .unwrap()
                            .all_done()
                    );
                    let log = Rc::new(RefCell::new(Vec::new()));
                    let callback_core = core.clone();
                    let callback_log = Rc::clone(&log);
                    let callback_expected = expected.clone();
                    let prompt = Prompt::new(
                        core.ui_borrow()
                            .prompt(),
                        PromptOptions {
                            continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                                Box::new(|_, _, _, _| PromptResult::PROMPT_CONTINUE),
                                Some(Box::new(move || {
                                    callback_core
                                        .client_borrow()
                                        .with_clients(|clients| {
                                            let client = clients
                                                .client(key)
                                                .unwrap();
                                            assert!(client.teardown_started());
                                            assert_eq!(client.exit_reply(), &callback_expected);
                                        });
                                    callback_log
                                        .borrow_mut()
                                        .push("prompt freed before reason cleared");
                                })),
                            ))),
                            ..PromptOptions::default()
                        },
                    );
                    core.ui_borrow()
                        .with_client_view_mut(key, |view| view.install_prompt(prompt))
                        .unwrap();

                    crate::server::client_loop::check_exit(core.server_borrow(), key, false);
                    let revision = core.deadline_revision_cutoff();
                    assert!(
                        core.mux_borrow()
                            .deadlines()
                            .is_armed(DeadlineOwner::Client(key), DeadlineKind::ClientExit)
                    );
                    crate::server::client_loop::check_exit(core.server_borrow(), key, false);
                    assert_eq!(core.deadline_revision_cutoff(), revision);
                    // Independently exercise the file wait with the already-armed deadline.
                    view.update(|client| client.apply_flags(ClientFlags::empty(), ClientFlags::CONTROL));
                    crate::server::client_loop::check_exit(core.server_borrow(), key, false);
                    assert_eq!(core.deadline_revision_cutoff(), revision);
                    assert!(!view.read(|client| {
                        client
                            .flags()
                            .contains(ClientFlags::EXITED)
                    }));
                    view.update(|client| client.apply_flags(ClientFlags::CONTROL, ClientFlags::empty()));

                    crate::server::client_loop::check_exit(core.server_borrow(), key, true);

                    assert!(view.read(|client| {
                        client
                            .flags()
                            .contains(ClientFlags::EXITED)
                    }));
                    view.read(|client| assert_eq!(client.exit_reply(), &expected));
                    assert_eq!(ClientFiles::new(clients).pending_bytes(file), 11);
                    assert!(
                        !store
                            .state(key)
                            .unwrap()
                            .all_done()
                    );
                    let exit_revision = core.deadline_revision_cutoff();
                    crate::server::client_loop::check_exit(core.server_borrow(), key, true);
                    assert_eq!(core.deadline_revision_cutoff(), exit_revision);
                    tokio::time::timeout(Duration::from_secs(2), driver.flush_peer(peer_id))
                        .await
                        .unwrap()
                        .unwrap();
                    let expected_frame = match &expected {
                        ExitReply::Exit {
                            ..
                        } => {
                            let mut payload = 7_i32
                                .to_ne_bytes()
                                .to_vec();
                            payload.extend_from_slice(b"reason-\xff\0");
                            (u32::from(MessageType::MSG_EXIT), payload)
                        }
                        ExitReply::Detach {
                            ..
                        } => (u32::from(MessageType::MSG_DETACHKILL), b"session-\xfe\0".to_vec()),
                        ExitReply::Shutdown => (u32::from(MessageType::MSG_SHUTDOWN), Vec::new()),
                    };
                    assert_eq!(read_exit_frame(&mut peer), expected_frame, "exit kind {expected:?}");
                    assert_eq!(
                        std::io::Read::read(&mut peer, &mut [0])
                            .unwrap_err()
                            .kind(),
                        std::io::ErrorKind::WouldBlock
                    );
                    log.borrow_mut()
                        .push("one raw exit frame sent with reason retained");

                    crate::server::server_client_lost(core.server_borrow(), key);

                    let released = match expected {
                        ExitReply::Exit {
                            status,
                            ..
                        } => ExitReply::Exit {
                            status,
                            message: None,
                        },
                        ExitReply::Detach {
                            mode,
                            ..
                        } => ExitReply::Detach {
                            mode,
                            session: BString::default(),
                        },
                        ExitReply::Shutdown => ExitReply::Shutdown,
                    };
                    view.read(|client| assert_eq!(client.exit_reply(), &released));
                    assert_eq!(
                        *log.borrow(),
                        ["one raw exit frame sent with reason retained", "prompt freed before reason cleared"]
                    );
                    crate::control::control_lifecycle_dispatch(
                        control,
                        driver
                            .io_context()
                            .io(),
                    );
                    let mut budget = 64;
                    driver.dispatch_file_work(&mut budget);
                    assert_eq!(clients.with_clients(|clients| clients.client_pins(key)), Some(0));
                    let mut cutoff = core.deferred_free_turn_cutoff(64);
                    assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(key)));
                    crate::server::client_lifecycle::free_deferred(core.server_borrow(), key);
                }
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// A return reply replaces its message bytes without changing status or flags other than EXIT.
        #[test]
        fn exit_reply_message_preserves_bytes_and_status() {
            // Given
            let mut client = Client::empty();
            client.flags = ClientFlags::ATTACHED;
            client.set_exit_status(7);
            client
                .peer_identity
                .exit_reply_mut()
                .set_message(BString::from(b"previous"));

            for message in [b"denied-\xff".as_slice(), b""] {
                // When
                client.exit_with_message(BString::from(message));

                // Then
                assert_eq!(
                    client.exit_reply(),
                    &ExitReply::Exit {
                        status: 7,
                        message: Some(BString::from(message))
                    },
                    "exit message or status changed"
                );
                assert_eq!(client.flags, ClientFlags::ATTACHED | ClientFlags::EXIT, "state bits changed");
            }
        }

        /// A detach reply ignores return messages because their bytes can never reach the wire.
        #[test]
        fn exit_reply_ignores_return_messages_after_detach() {
            let mut client = Client::empty();
            client.flags = ClientFlags::ATTACHED;
            client.request_detach(DetachMode::Detach, BString::from(b"session-\xff"));
            client.flags = ClientFlags::ATTACHED;
            let expected = client
                .exit_reply()
                .clone();

            for message in [b"denied-\xff".as_slice(), b""] {
                client.exit_with_message(BString::from(message));

                assert_eq!(client.exit_reply(), &expected, "detach reply changed");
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
                assert_eq!(client.pause_age(), expected.unwrap_or(7), "{name:?}");
            }
        }
    }

    mod state {
        use super::*;

        /// Given a new client, when its owned state is inspected, then no attachment or key table exists.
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
            assert_eq!(client.last_key(), Key::default(), "last key differs from zero-filled C state");
        }

        /// Given a client with an active table, when a reference is cloned and the client clears its table,
        /// then the snapshot remains usable and the client releases its reference.
        #[test]
        fn clearing_key_table_keeps_a_callback_snapshot_alive() {
            // Given
            let _core = crate::app::core::test_support::test_core();
            let mut client = Client::empty();
            assert!(
                client
                    .set_key_table(
                        KeyTableRef::lookup(
                            _core
                                .client_borrow()
                                .bindings(),
                            b"root",
                            true
                        )
                        .expect("root table was not created"),
                    )
                    .is_none()
            );
            let snapshot = client
                .key_table_ref()
                .expect("client table was not assigned");
            // When
            client
                .clear_key_table()
                .unwrap()
                .release();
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

    mod repeat_timing {
        use super::*;

        /// Given repeatable and ordinary bindings, when timing first, changed and repeated keys, then only eligible keys repeat.
        #[test]
        fn initial_delay_applies_only_to_a_new_repeat_sequence() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let clients = core.client_borrow();
            let mux = core.mux_borrow();
            let globals = mux.globals();
            let session = test_support::session(&core, b"repeat");
            for name in [b"repeat-time".as_slice(), b"initial-repeat-time"] {
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_default(crate::config::options::OptionDef::find(name).unwrap(), None);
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
                    let mut options = globals
                        .global_session_options()
                        .borrow_mut();
                    options.set_number(b"repeat-time", repeat);
                    options.set_number(b"initial-repeat-time", initial);
                }
                clients
                    .bindings()
                    .add(
                        core.format_borrow()
                            .characters(),
                        b"timing",
                        key,
                        None,
                        repeatable,
                        Some(Rc::new(CmdList::new(
                            clients
                                .queue()
                                .list_groups(),
                            mux.widths(),
                        ))),
                    );
                let table = KeyTableRef::lookup(clients.bindings(), b"timing", false).unwrap();
                let binding = table
                    .table()
                    .binding_cloned(key)
                    .unwrap();
                client
                    .flags
                    .set(ClientFlags::REPEAT, repeating);
                client.record_key_binding(last_key);
                // When / Then
                let owner = OptionOwner::Session(session);
                let repeat = core
                    .options(owner)
                    .number(b"repeat-time") as u32;
                let initial = core
                    .options(owner)
                    .number(b"initial-repeat-time") as u32;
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
            let globals = core
                .mux_borrow()
                .globals();
            globals
                .global_session_options()
                .borrow_mut()
                .set_default(crate::config::options::OptionDef::find(b"assume-paste-time").unwrap(), None);
            globals
                .global_session_options()
                .borrow_mut()
                .set_number(b"assume-paste-time", 0);
            let mut client = Client::empty();
            client.session = Some(session);
            client
                .flags
                .insert(ClientFlags::ASSUME_PASTING | ClientFlags::BRACKET_PASTING);
            // When / Then
            let threshold = core
                .options(OptionOwner::Session(session))
                .number(b"assume-paste-time");
            assert!(
                !client.is_assume_paste(core.client_borrow(), threshold),
                "bracket paste became assumed paste"
            );
            client
                .flags
                .remove(ClientFlags::BRACKET_PASTING);
            assert!(
                !client.is_assume_paste(core.client_borrow(), threshold),
                "disabled timing became assumed paste"
            );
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
            ServerActions::new(core.server_borrow()).detach_client(key, DetachMode::KillParent);
            let client = core
                .client_borrow()
                .with_clients_mut(|clients| {
                    assert!(clients.detach_client(key));
                    assert_eq!(clients.unpin_client(key), Ok(0));
                    clients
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
            assert_eq!(
                client.exit_reply(),
                &ExitReply::Detach {
                    mode: DetachMode::KillParent,
                    session: BString::from(b"work-\xff")
                },
                "exit kind or session name changed"
            );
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
            ServerActions::new(core.server_borrow()).detach_client(key, DetachMode::KillParent);
            let client = core
                .client_borrow()
                .with_clients_mut(|clients| {
                    assert!(clients.detach_client(key));
                    assert_eq!(clients.unpin_client(key), Ok(0));
                    clients
                        .remove_client(key)
                        .expect("detached client fixture")
                });
            // Then
            assert_eq!(
                client.exit_reply(),
                &ExitReply::default(),
                "second detach replaced the pending exit or stored a session name"
            );
        }
    }

    fn remove_test_client(core: &CoreState, key: ClientKey) {
        let owner = core
            .client_borrow()
            .with_clients_mut(|clients| {
                assert!(clients.detach_client(key));
                assert_eq!(clients.unpin_client(key), Ok(0));
                clients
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

        for key in ServerActions::new(core.server_borrow()).active_clients() {
            let name = core
                .client_borrow()
                .with_clients(|clients| {
                    clients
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
            core.client_borrow()
                .with_clients(|clients| {
                    clients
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
        let clients = core.client_borrow();
        let first = register_test_client(&core, b"first");
        let second = register_test_client(&core, b"second");
        let third = register_test_client(&core, b"third");
        let fourth = register_test_client(&core, b"fourth");
        let mut visited = Vec::new();

        // When
        for key in ServerActions::new(core.server_borrow()).active_clients() {
            let name = clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                client
                    .name()
                    .to_vec()
            });
            if name == b"first" {
                clients.with_clients_mut(|clients| assert!(clients.detach_client(second)));
                remove_test_client(&core, third);
            }
            visited.push(name);
        }

        // Then
        assert_eq!(visited, [b"first".to_vec(), b"fourth".to_vec()]);
        assert!(clients.with_clients(|clients| {
            clients
                .client(second)
                .is_some()
        }));
        assert!(clients.with_clients(|clients| {
            clients
                .client(third)
                .is_none()
        }));

        let detached = clients.with_clients_mut(|clients| {
            assert_eq!(clients.unpin_client(second), Ok(0));
            clients
                .remove_client(second)
                .expect("detached second client")
        });
        drop(detached);
        for key in [first, fourth] {
            remove_test_client(&core, key);
        }
    }
}
