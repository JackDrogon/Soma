use super::ClientBorrow;
use crate::client::client_state::ClientState;
use crate::config::options::OptionOwner;
use crate::deadline::{DeadlineKind, DeadlineOwner, DeadlineState};
use crate::emulator::drawing_context::DrawingContext;
use crate::emulator::screen_output::ScreenOutputCommand;
use crate::kernel::RootId;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::environment::Environment;
use crate::kernel::log_key::LogKey;
use crate::kernel::model_key::{ClientKey, SessionKey, WindowKey};
use crate::kernel::pane_id::PaneId;
use crate::kernel::theme::ClientTheme;
use crate::mux::options::OptionView;
use crate::runtime::DeadlineDispatchOrder;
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
use crate::platform::log::LogBytes;
use crate::platform::shell::checkshell;
use crate::text::c_string_bytes;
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
    pub fn release_owner(mut self, tty: &TtyState) {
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
        crate::log_debug!("client {} name is {}", LogKey::new(self.key()), LogBytes::new(self.name()));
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
    /// Borrows the client's terminal, in whatever state it is (unopened, started or suspended).
    pub fn tty(&self) -> &Tty {
        self.terminal
            .tty()
    }

    /// Mutably borrows the client's terminal; the caller stays responsible for lifecycle ordering.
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

    /// Whether terminal startup has committed the terminal's active modes, not merely identified it.
    pub fn terminal_started(&self) -> bool {
        self.terminal
            .started()
    }

    /// Lends the owned terminal component for capability discovery without exposing client orchestration.
    pub fn terminal_mut(&mut self) -> &mut ClientTerminal {
        &mut self.terminal
    }

    /// Pixel size of one terminal cell; `None` until terminal startup, even if identify reported it earlier.
    pub fn terminal_cell_pixels(&self) -> Option<Size> {
        self.terminal
            .cell_pixels()
    }

    /// Terminal height in rows; `None` until terminal startup.
    pub fn terminal_height(&self) -> Option<u32> {
        self.terminal
            .height()
    }

    /// How many colours the terminal supports (RGB counts above 256); `None` without a started terminal.
    pub fn terminal_colours(&self) -> Option<u32> {
        self.terminal
            .colours()
    }

    /// Whether identify installed a terminal description, even if terminal startup has not completed.
    pub fn has_terminal_description(&self) -> bool {
        self.terminal
            .has_term()
    }

    /// Whether the installed terminal description has capability `name`; the client must already have one.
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

    /// The raw `name=value` capability snapshot the client sent at identify, in receive order.
    pub fn term_caps(&self) -> &[BString] {
        self.terminal
            .term_caps()
    }

    /// Output bytes accepted for this client, including bytes the transport has not written yet (`#{client_written}`).
    pub fn written(&self) -> usize {
        self.terminal
            .written()
    }

    /// Output bytes discarded for this client by output and transport cleanup (`#{client_discarded}`).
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

    /// The terminal features in force: those added minus explicit exclusions.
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
            Some(BString::from(c_string_bytes(path)))
        });
        if let Some(path) = path {
            core.output()
                .send(key, TtyOutputCommand::Status(TtyCode::TTYC_SWD, &path));
        }
    }

    /// Selects the validated global default shell, falling back to `PATH_BSHELL` when invalid.
    pub fn default_shell(core: ClientBorrow<'_>) -> BString {
        let mut shell = core
            .options()
            .at(OptionOwner::GlobalSession)
            .string(b"default-shell");
        if !checkshell(&shell) {
            shell = PATH_BSHELL
                .as_bytes()
                .into();
        }
        let end = c_string_bytes(&shell).len();
        shell.truncate(end);
        shell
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

/// Test hooks other contexts' tests use; each forwards to one private field of the client aggregate, and no field is
/// widened for them.
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod test_hooks {
    use super::{Client, IdentifiedDescriptors};
    use crate::kernel::RootId;
    use crate::kernel::client_flags::ClientFlags;
    use crate::kernel::colour::{Colour, ThemeColour};
    use crate::kernel::model_key::{ClientKey, SessionKey};
    use crate::kernel::theme::ClientTheme;
    use crate::runtime::DeadlineDispatchOrder;
    use crate::runtime::witness::Descriptor;
    use crate::tmux_transport::PeerSender;
    use crate::tty::features::TerminalFeatures;
    use jiff::Timestamp;
    use std::os::fd::{OwnedFd, RawFd};

    /// `Client::empty`: a client with no identity, terminal or peer.
    pub fn empty() -> Client {
        Client::empty()
    }

    /// `Client::touch_activity`.
    pub fn touch_activity(client: &mut Client, time: Timestamp) {
        client.touch_activity(time);
    }

    /// `Client::set_theme`.
    pub fn set_theme(client: &mut Client, theme: ClientTheme) {
        client.set_theme(theme);
    }

    /// `Client::theme_colours`.
    pub fn theme_colours(client: &Client) -> &[Colour; ThemeColour::COUNT] {
        client.theme_colours()
    }

    /// `Client::set_theme_colours`.
    pub fn set_theme_colours(client: &mut Client, colours: [Colour; ThemeColour::COUNT]) {
        client.set_theme_colours(colours);
    }

    /// `Client::set_theme_colour`.
    pub fn set_theme_colour(client: &mut Client, colour: ThemeColour, value: Colour) {
        client.set_theme_colour(colour, value);
    }

    /// `Client::term_features`.
    pub fn term_features(client: &Client) -> TerminalFeatures {
        client.term_features()
    }

    /// `Client::peer_sender`.
    pub fn peer_sender(client: &Client) -> Option<PeerSender> {
        client.peer_sender()
    }

    /// `Client::mark_dead`.
    pub fn mark_dead(client: &mut Client) {
        client.mark_dead();
    }

    /// `Client::set_registry_identity`.
    pub fn set_registry_identity(client: &mut Client, core: RootId, key: ClientKey) {
        client.set_registry_identity(core, key);
    }

    /// `Client::acknowledge_redraw`.
    pub fn acknowledge_redraw(client: &mut Client, bytes: usize) -> bool {
        client.acknowledge_redraw(bytes)
    }

    /// `Input::set_click_deadline_order` of the client's input state.
    pub fn input_set_click_deadline_order(client: &mut Client, order: DeadlineDispatchOrder) {
        client
            .input_mut()
            .set_click_deadline_order(order);
    }

    /// `Input::set_repeat_deadline_order` of the client's input state.
    pub fn input_set_repeat_deadline_order(client: &mut Client, order: DeadlineDispatchOrder) {
        client
            .input_mut()
            .set_repeat_deadline_order(order);
    }

    /// `PeerIdentity::set_fd` of the client's connection identity.
    pub fn set_fd(client: &mut Client, fd: RawFd) {
        client
            .peer_identity_mut()
            .set_fd(fd);
    }

    /// `IdentifiedDescriptors::replace_stdin`.
    pub fn replace_stdin(identified: &mut IdentifiedDescriptors, descriptor: Option<Descriptor<OwnedFd>>) {
        identified.replace_stdin(descriptor);
    }

    /// `IdentifiedDescriptors::replace_stdout`.
    pub fn replace_stdout(identified: &mut IdentifiedDescriptors, descriptor: Option<Descriptor<OwnedFd>>) {
        identified.replace_stdout(descriptor);
    }

    /// `IdentifiedDescriptors::has_stdout`.
    pub fn has_stdout(identified: &IdentifiedDescriptors) -> bool {
        identified.has_stdout()
    }

    /// The client's private flag set, for setup that needs a flag no client step sets alone.
    pub fn flags_mut(client: &mut Client) -> &mut ClientFlags {
        &mut client.flags
    }

    /// The client's private attachment, for setup that attaches without the attachment step's effects.
    pub fn session_mut(client: &mut Client) -> &mut Option<SessionKey> {
        &mut client.session
    }

    /// The client's private pause age, for setup that stores an age `pause-after` parsing cannot produce.
    pub fn pause_age_mut(client: &mut Client) -> &mut u32 {
        &mut client.pause_age
    }

    /// `Input::last_activity_time` of the client's input state.
    pub fn input_last_activity_time(client: &Client) -> Timestamp {
        client
            .input
            .last_activity_time()
    }

    /// `PeerIdentity::take_peer` of the client's connection identity.
    pub fn take_peer(client: &mut Client) -> Option<PeerSender> {
        client
            .peer_identity
            .take_peer()
    }

    /// `PeerIdentity::set_peer` of the client's connection identity.
    pub fn set_peer(client: &mut Client, peer: PeerSender) {
        client
            .peer_identity
            .set_peer(peer);
    }

    /// `Client::identify_name`: commits the identified name.
    pub fn identify_name(client: &mut Client, terminal_name: Option<bstr::BString>) {
        client.identify_name(terminal_name);
    }

    /// `Client::teardown_started`: whether loss is already admitted.
    pub fn teardown_started(client: &Client) -> bool {
        client.teardown_started()
    }
}

#[cfg(test)]
mod tests {
    mod tty_cursor {
        use crate::client::test_support::ClientFixture;
        use crate::tty::TtyOutputCommand;
        use crate::tty::test_support::tty;

        #[test]
        fn unknown_cursor_uses_absolute_position_and_zero_width_has_no_last_column() {
            use crate::config::options::OptionDef;

            let fixture = ClientFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            let clients = fixture.borrow();
            {
                let globals = fixture
                    .mux()
                    .globals();
                let mut global_options = globals
                    .global_options()
                    .borrow_mut();
                for name in ["terminal-overrides", "terminal-features"] {
                    let definition = OptionDef::find(name.as_bytes()).expect("terminal option is in the schema");
                    global_options.set_default(definition, None);
                }
            }
            let caps =
                [bstr::BString::from(b"clear=\x1B[H\x1B[2J"), bstr::BString::from(b"cup=\x1B[%i%p1%d;%p2%dH")];
            let term = fixture
                .create_term(key, b"test", &caps)
                .expect("test terminal has clear and cup");
            fixture.with_tty(key, |terminal| {
                terminal.install_term(term);
                tty::set_cursor_x(terminal, None);
                tty::set_cursor_row(terminal, None);
            });
            clients
                .output()
                .send(key, TtyOutputCommand::Cursor(3, 4));
            assert_eq!(fixture.bytes(key), b"\x1B[5;4H");
            fixture.with_tty(key, |terminal| {
                assert_eq!((tty::cursor_column(terminal), tty::cursor_row(terminal)), (Some(3), Some(4)));

                tty::clear_output(terminal);
                tty::set_cursor_x(terminal, Some(3));
                tty::set_cursor_row(terminal, None);
                let upper = tty::region_upper(terminal);
                tty::set_region(terminal, upper, 23);
            });
            clients
                .output()
                .send(key, TtyOutputCommand::Cursor(0, 0));
            assert_eq!(fixture.bytes(key), b"\r\n");
            fixture.with_tty(key, |terminal| {
                assert_eq!((tty::cursor_column(terminal), tty::cursor_row(terminal)), (Some(0), Some(0)));

                tty::set_width(terminal, 0);
                assert_eq!(tty::last_column(terminal), None);
                assert_eq!(tty::last_row(terminal), Some(23));
                tty::clear_output(terminal);
            });
            clients
                .output()
                .send(key, TtyOutputCommand::Cursor(0, 0));
            assert!(
                fixture
                    .bytes(key)
                    .is_empty()
            );
            let term = fixture.with_tty(key, |terminal| terminal.take_term());
            drop(term);
        }
    }

    mod raw_output {
        use crate::client::test_support::ClientFixture;
        use crate::emulator::drawing_context::DrawingContext;
        use crate::emulator::screen_output::ScreenOutputCommand;
        use crate::kernel::cell::GRID_DEFAULT_CELL;
        use crate::kernel::model_key::ClientKey;
        use crate::tty::test_support::{term_caps, tty};
        use crate::tty::{TtyFlags, TtyOutputCommand};

        /// A live, unopened terminal with a registered client, without terminal capabilities.
        fn execute_raw(fixture: &ClientFixture, key: ClientKey, bytes: &[u8]) {
            fixture
                .borrow()
                .output()
                .send(
                    key,
                    TtyOutputCommand::Command(ScreenOutputCommand::RawString(bytes), &DrawingContext::default()),
                );
        }

        /// Given raw non-UTF-8 bytes, when sent, then output preserves every byte and invalidates drawing state.
        #[test]
        fn raw_bytes_keep_order_and_invalidate_the_terminal() {
            // Given
            let fixture = ClientFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            fixture.with_tty(key, |tty| {
                tty.install_term(Box::new(term_caps::unregistered(b"test")));
                tty::set_cursor_x(tty, Some(3));
            });
            // When
            execute_raw(&fixture, key, b"first\0\xff");
            execute_raw(&fixture, key, b"second");
            // Then
            let output = fixture.bytes(key);
            assert_eq!(output, b"first\0\xffsecond", "raw output {output:?}");
            fixture.with_tty(key, |tty| {
                assert_eq!(tty::cursor_column(tty), None, "raw output must forget the cursor");
                assert_eq!(
                    *tty::current_attributes(tty),
                    GRID_DEFAULT_CELL,
                    "raw output must forget attributes"
                );
                assert!(
                    tty.flags()
                        .contains(TtyFlags::NO_BLOCK),
                    "raw output must not be discarded later"
                );
            });
        }
    }

    mod drawing_output {
        use crate::client::test_support::ClientFixture;
        use crate::emulator::grid::LineFlags;
        use crate::emulator::screen::Screen;
        use crate::emulator::screen_output::CellStyle;
        use crate::emulator::test_support::grid::{view_set_cell, view_set_cells};
        use crate::kernel::attributes::CellAttributes;
        use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
        use crate::kernel::colour::{AnsiColour, Colour};
        use crate::kernel::geometry::{Point, Size};
        use crate::kernel::model_key::ClientKey;
        use crate::text::utf8::Utf8Char;
        use crate::tty::TtyOutputCommand;
        use crate::tty::test_support::{term_caps, tty};

        fn drawing_fixture() -> (ClientFixture, ClientKey) {
            let fixture = ClientFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            let extended_keys = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(extended_keys, None);
            fixture.with_tty(key, |tty| {
                let mut term = Box::new(term_caps::unregistered(b"underline"));
                for capability in [
                    b"colors=256".as_slice(),
                    b"AX",
                    b"setaf=\\E[3%p1%dm",
                    b"setab=\\E[4%p1%dm",
                    b"Setulc1=\\E[58::5::%p1%dm",
                    b"Setulc=\\E[58::2::%p1%{65536}%/%d::%p1%{256}%/%{255}%&%d::%p1%{255}%&%d%;m",
                    b"ol=\\E[59m",
                    b"bold=\\E[1m",
                    b"sgr0=\\E[m\\017",
                    b"cup=\\E[%i%p1%d;%p2%dH",
                    b"ech=\\E[%p1%dX",
                    b"Hls=\\E]8;%?%p1%l%tid=%p1%s%;;%p2%s\\E\\\\",
                ] {
                    term.apply(capability, true);
                }
                tty.install_term(term);
                tty.set_size(
                    Size {
                        width: 24,
                        height: 5,
                    },
                    Size::default(),
                );
                tty::invalidate_attributes(tty);
                tty::set_cursor_x(tty, Some(0));
                tty::set_cursor_row(tty, Some(0));
            });
            (fixture, key)
        }

        fn underline_cell(byte: u8, colour: Colour) -> Cell {
            Cell {
                character: Utf8Char::from_byte(byte),
                underline_colour: colour,
                ..GRID_DEFAULT_CELL
            }
        }

        fn emit_cell(fixture: &ClientFixture, key: ClientKey, cell: &Cell) {
            let clients = fixture.borrow();
            clients
                .output()
                .send(key, TtyOutputCommand::Cell(cell, CellStyle::default()));
        }

        fn emit_line(fixture: &ClientFixture, key: ClientKey, cells: &[Cell]) {
            let mut screen = line_screen(fixture);
            for (x, cell) in cells
                .iter()
                .enumerate()
            {
                view_set_cell(screen.grid_mut(), x as u32, 0, cell);
            }
            emit_screen_line(fixture, key, &screen, cells.len() as u32);
        }

        /// A one-row screen as wide as the fixture terminal, with its own hyperlink registry.
        fn line_screen(fixture: &ClientFixture) -> Screen {
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .emulator()
                    .screen_resources(),
                24,
                1,
                0,
            );
            screen
        }

        /// Draws the first `count` cells of `screen`'s row as a pane line, with the screen's own links.
        fn emit_screen_line(fixture: &ClientFixture, key: ClientKey, screen: &Screen, count: u32) {
            fixture
                .borrow()
                .output()
                .send(
                    key,
                    TtyOutputCommand::DrawLine {
                        screen,
                        source: Point {
                            x: 0,
                            y: 0,
                        },
                        count,
                        destination: Point {
                            x: 0,
                            y: 0,
                        },
                        style: None,
                    },
                );
        }

        /// Given a linked pane cell, when a border cell (drawn without any hyperlink registry) follows it, then the
        /// terminal's link is closed before the border: the border must not become part of the link.
        #[test]
        fn a_border_after_a_linked_cell_closes_the_link() {
            // Given
            let (fixture, key) = drawing_fixture();
            let mut screen = line_screen(&fixture);
            let link = screen
                .hyperlinks()
                .expect("a screen has a hyperlink registry")
                .put(b"file:///x", None)
                .expect("short URI");
            let linked = Cell {
                character: Utf8Char::from_byte(b'A'),
                link: Some(link),
                ..GRID_DEFAULT_CELL
            };
            view_set_cell(screen.grid_mut(), 0, 0, &linked);
            emit_screen_line(&fixture, key, &screen, 1);
            // When
            let border = Cell {
                character: Utf8Char::from_byte(b'|'),
                ..GRID_DEFAULT_CELL
            };
            emit_cell(&fixture, key, &border);
            // Then
            assert_eq!(fixture.bytes(key), b"\x1b]8;id=tmux1;file:///x\x1b\\A\x1b]8;;\x1b\\|");
        }

        /// Given a linked cell drawn without a registry (so the terminal opened nothing), when the same link is drawn
        /// with its registry, then it is opened: the cache tracks what the terminal has, not what was asked for.
        #[test]
        fn a_link_drawn_without_its_registry_is_not_remembered_as_open() {
            // Given
            let (fixture, key) = drawing_fixture();
            let mut screen = line_screen(&fixture);
            let link = screen
                .hyperlinks()
                .expect("a screen has a hyperlink registry")
                .put(b"file:///x", None)
                .expect("short URI");
            let linked = Cell {
                character: Utf8Char::from_byte(b'A'),
                link: Some(link),
                ..GRID_DEFAULT_CELL
            };
            emit_cell(&fixture, key, &linked);
            // When
            view_set_cell(screen.grid_mut(), 0, 0, &linked);
            emit_screen_line(&fixture, key, &screen, 1);
            // Then
            assert_eq!(fixture.bytes(key), b"A\x1b]8;id=tmux1;file:///x\x1b\\\rA");
        }

        #[test]
        fn palette_underline_is_reset_between_output_batches() {
            let (fixture, key) = drawing_fixture();
            emit_cell(&fixture, key, &underline_cell(b'A', Colour::Palette(9)));
            let clients = fixture.borrow();
            clients
                .output()
                .send(key, TtyOutputCommand::Reset);
            emit_cell(&fixture, key, &underline_cell(b'B', Colour::Default));
            assert_eq!(fixture.bytes(key), b"\x1b[58:5:9mA\x1b[m\x0fB");
        }

        #[test]
        fn palette_underline_is_cleared_within_one_output_batch() {
            let (fixture, key) = drawing_fixture();
            emit_cell(&fixture, key, &underline_cell(b'A', Colour::Palette(9)));
            emit_cell(&fixture, key, &underline_cell(b'B', Colour::Default));
            assert_eq!(fixture.bytes(key), b"\x1b[58:5:9mA\x1b[59mB");
        }

        #[test]
        fn rgb_underline_is_reset_between_output_batches() {
            let (fixture, key) = drawing_fixture();
            emit_cell(&fixture, key, &underline_cell(b'A', Colour::Rgb(255, 0, 0)));
            let clients = fixture.borrow();
            clients
                .output()
                .send(key, TtyOutputCommand::Reset);
            emit_cell(&fixture, key, &underline_cell(b'B', Colour::Default));
            assert_eq!(fixture.bytes(key), b"\x1b[58:2:255:0:0mA\x1b[m\x0fB");
        }

        #[test]
        fn foreground_changes_do_not_repeat_palette_underline() {
            let (fixture, key) = drawing_fixture();
            let mut cell = underline_cell(b'A', Colour::Palette(9));
            cell.foreground = Colour::Basic(AnsiColour::Black);
            emit_cell(&fixture, key, &cell);
            cell.character = Utf8Char::from_byte(b'B');
            cell.foreground = Colour::Basic(AnsiColour::Red);
            emit_cell(&fixture, key, &cell);
            let clients = fixture.borrow();
            clients
                .output()
                .send(key, TtyOutputCommand::Reset);
            assert_eq!(fixture.bytes(key), b"\x1b[30m\x1b[58:5:9mA\x1b[31mB\x1b[m\x0f");
        }

        #[test]
        fn removing_bold_still_resets_underline_colour() {
            let (fixture, key) = drawing_fixture();
            let mut cell = underline_cell(b'A', Colour::Palette(9));
            cell.attributes = CellAttributes::BRIGHT;
            emit_cell(&fixture, key, &cell);
            emit_cell(&fixture, key, &underline_cell(b'B', Colour::Default));
            assert_eq!(fixture.bytes(key), b"\x1b[58:5:9m\x1b[1mA\x1b[m\x0fB");
        }

        #[test]
        fn full_line_runs_preserve_changes_only_in_underline_colour() {
            for (colour, prefix) in [
                (Colour::Palette(9), b"\x1b[58:5:9m".as_slice()),
                (Colour::Rgb(255, 0, 0), b"\x1b[58:2:255:0:0m".as_slice()),
            ] {
                let (fixture, key) = drawing_fixture();
                emit_line(&fixture, key, &[underline_cell(b'A', colour), underline_cell(b'B', Colour::Default)]);
                let expected = [prefix, b"A\x1b[59mB"].concat();
                assert_eq!(fixture.bytes(key), expected, "{colour:?}");
            }
        }

        #[test]
        fn blank_erase_runs_stop_at_underline_colour_changes() {
            for (colour, prefix) in [
                (Colour::Palette(9), b"\x1b[58:5:9m".as_slice()),
                (Colour::Rgb(255, 0, 0), b"\x1b[58:2:255:0:0m".as_slice()),
            ] {
                let (fixture, key) = drawing_fixture();
                let mut cells = [GRID_DEFAULT_CELL; 24];
                cells[..12].fill(underline_cell(b' ', colour));
                emit_line(&fixture, key, &cells);
                let expected = [prefix, b" \x1b[11X\x1b[59m\x1b[1;13H \x1b[11X"].concat();
                assert_eq!(fixture.bytes(key), expected, "{colour:?}");
            }
        }

        #[test]
        fn black_underline_reset_sentinel_keeps_the_requested_colour() {
            let (fixture, key) = drawing_fixture();
            emit_cell(&fixture, key, &underline_cell(b'A', Colour::Rgb(255, 0, 0)));
            emit_cell(&fixture, key, &underline_cell(b'B', Colour::Basic(AnsiColour::Black)));
            emit_cell(&fixture, key, &underline_cell(b'C', Colour::Default));
            assert_eq!(fixture.bytes(key), b"\x1b[58:2:255:0:0mA\x1b[m\x0f\x1b[58:5:0mB\x1b[59mC",);
        }

        #[test]
        fn wrapped_line_requires_the_cursor_on_the_preceding_terminal_row() {
            for row in [None, Some(tty::UNKNOWN_ROW), Some(0), Some(3), Some(4), Some(5)] {
                let fixture = ClientFixture::new();
                let key = fixture.terminal_client(b"tty-deadline-test");
                let definition =
                    crate::config::options::OptionDef::find(b"extended-keys").expect("extended-keys option");
                let globals = fixture
                    .mux()
                    .globals();
                globals
                    .global_options()
                    .borrow_mut()
                    .set_default(definition, None);
                let mut screen = Screen::default();
                screen.init(
                    fixture
                        .emulator()
                        .screen_resources(),
                    20,
                    2,
                    0,
                );
                view_set_cells(screen.grid_mut(), 0, 1, &GRID_DEFAULT_CELL, b"AAAAAAAAAAAAAAAAAAAA");
                screen
                    .grid_mut()
                    .line_mut(0)
                    .insert_flags(LineFlags::WRAPPED);
                fixture.with_tty(key, |tty| {
                    let mut term = Box::new(term_caps::unregistered(b"wrap"));
                    term.apply(b"cup=\\E[%i%p1%d;%p2%dH", true);
                    tty.install_term(term);
                    tty.set_size(
                        Size {
                            width: 20,
                            height: 10,
                        },
                        Size::default(),
                    );
                    tty::invalidate_attributes(tty);
                    tty::set_cursor_x(tty, Some(20));
                    tty::set_cursor_row(tty, row);
                });
                fixture
                    .borrow()
                    .output()
                    .send(
                        key,
                        TtyOutputCommand::DrawLine {
                            screen: &screen,
                            source: Point {
                                x: 0,
                                y: 1,
                            },
                            count: 20,
                            destination: Point {
                                x: 0,
                                y: 5,
                            },
                            style: None,
                        },
                    );
                let bytes = fixture.bytes(key);
                let expected = if row == Some(4) {
                    b"AAAAAAAAAAAAAAAAAAAA".as_slice()
                } else {
                    b"\x1b[6;1HAAAAAAAAAAAAAAAAAAAA".as_slice()
                };
                assert_eq!(bytes, expected, "cursor row {row:?}");
            }
        }

        #[test]
        fn application_escape_output_uses_only_the_terminal_capability() {
            for capability in [b"".as_slice(), b"Enesc=\\E[?7727h"] {
                let fixture = ClientFixture::new();
                let key = fixture.terminal_client(b"tty-deadline-test");
                fixture.with_tty(key, |tty| {
                    let mut term = Box::new(term_caps::unregistered(b"appesc"));
                    term.apply(capability, true);
                    tty.install_term(term);
                });
                let clients = fixture.borrow();
                clients
                    .output()
                    .send(
                        key,
                        TtyOutputCommand::Features {
                            extended_keys: false,
                            focus_events: false,
                        },
                    );
                let expected = if capability.is_empty() {
                    b"".as_slice()
                } else {
                    b"\x1b[?7727h"
                };
                assert_eq!(fixture.bytes(key), expected);
            }
        }
    }

    mod output_families {
        use crate::client::test_support::ClientFixture;
        use crate::emulator::drawing_context::DrawingContext;
        use crate::emulator::screen::{Screen, ScreenMode};
        use crate::emulator::screen_output::{CellStyle, ScreenOutputCommand};
        use crate::emulator::test_support::screen_output::clear_with;
        use crate::kernel::attributes::CellAttributes;
        use crate::kernel::cell::{Cell, CellFlags, GRID_DEFAULT_CELL};
        use crate::kernel::colour::Colour;
        use crate::kernel::geometry::Size;
        use crate::kernel::model_key::ClientKey;
        use crate::text::utf8::Utf8Char;
        use crate::tty::test_support::term_caps;
        use crate::tty::{TtyFlags, TtyOutputCommand};

        fn fixture(capabilities: &[&[u8]]) -> (ClientFixture, ClientKey) {
            let fixture = ClientFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            let extended_keys = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            let globals = fixture
                .mux()
                .globals();
            let options = globals.global_options();
            options
                .borrow_mut()
                .set_default(extended_keys, None);
            let mut term = Box::new(term_caps::unregistered(b"test"));
            for capability in capabilities {
                term.apply(capability, false);
            }
            fixture.with_tty(key, |tty| tty.install_term(term));
            (fixture, key)
        }

        fn send(fixture: &ClientFixture, key: ClientKey, command: TtyOutputCommand<'_>) {
            let clients = fixture.borrow();
            clients
                .output()
                .send(key, command);
        }

        fn bytes(fixture: &ClientFixture, key: ClientKey) -> Vec<u8> {
            fixture.bytes(key)
        }

        /// Given output at the redraw budget, when checked, then blocking discards once and rejects later bytes.
        #[test]
        fn reaching_the_output_budget_blocks_and_discards_pending_bytes() {
            // Given
            let runtime = crate::runtime::build_current_thread().expect("TTY block runtime");
            let _entered = runtime.enter();
            let (fixture, key) = fixture(&[]);
            let clients = fixture.borrow();
            fixture.with_tty(key, |tty| {
                tty.set_size(
                    Size {
                        width: 1,
                        height: 1,
                    },
                    Size::default(),
                );
            });
            send(&fixture, key, TtyOutputCommand::Bytes(b"12345678"));
            // When / Then
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::Block),
                0
            );
            fixture.with_tty(key, |tty| {
                assert!(
                    !tty.flags()
                        .contains(TtyFlags::BLOCK)
                );
            });
            send(&fixture, key, TtyOutputCommand::Bytes(b"9"));
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::Block),
                1
            );
            fixture.with_tty(key, |tty| {
                assert!(
                    tty.flags()
                        .contains(TtyFlags::BLOCK)
                );
                assert_eq!(tty.output_len(), 0, "blocking retained pending output");
            });
            send(&fixture, key, TtyOutputCommand::Bytes(b"later"));
            assert_eq!(bytes(&fixture, key), b"", "blocked output was sent");
            clients.with_clients(|clients| {
                assert_eq!(
                    clients
                        .client(key)
                        .unwrap()
                        .discarded(),
                    9
                );
            });
            send(&fixture, key, TtyOutputCommand::BlockExpired);
            clients.with_clients(|clients| {
                assert_eq!(
                    clients
                        .client(key)
                        .unwrap()
                        .discarded(),
                    14
                );
            });
        }

        /// Given NO_BLOCK with queued output, when drained and checked, then normal blocking becomes eligible again.
        #[test]
        fn no_block_lasts_only_until_output_drains() {
            // Given
            let (fixture, key) = fixture(&[]);
            let clients = fixture.borrow();
            fixture.with_tty(key, |tty| {
                tty.set_size(
                    Size {
                        width: 1,
                        height: 1,
                    },
                    Size::default(),
                );
                tty.insert_flags(TtyFlags::NO_BLOCK);
            });
            send(&fixture, key, TtyOutputCommand::Bytes(b"123456789"));
            // When / Then
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::Block),
                0
            );
            assert_eq!(bytes(&fixture, key), b"123456789", "NO_BLOCK discarded output");
            assert_eq!(
                clients
                    .output()
                    .send(key, TtyOutputCommand::Block),
                0
            );
            fixture.with_tty(key, |tty| {
                assert!(
                    !tty.flags()
                        .contains(TtyFlags::NO_BLOCK)
                );
            });
        }

        /// Given repeated attributes and a padding cell, only the first attributes and real cells are emitted.
        #[test]
        fn repeated_cells_reuse_attributes_and_padding_emits_nothing() {
            let (fixture, key) = fixture(&[b"bold=B", b"sgr0=R"]);
            let cell = Cell {
                character: Utf8Char::from_byte(b'x'),
                attributes: CellAttributes::BRIGHT,
                ..GRID_DEFAULT_CELL
            };
            let padding = Cell {
                flags: CellFlags::PADDING,
                ..cell
            };

            for cell in [&cell, &padding, &cell] {
                send(&fixture, key, TtyOutputCommand::Cell(cell, CellStyle::default()));
            }

            assert_eq!(bytes(&fixture, key), b"RBxx");
        }

        /// Given a full-width pane, line and area erasure retain the cheapest terminal capabilities.
        #[test]
        fn pane_line_and_area_erasure_keep_their_transcript() {
            let (fixture, key) = fixture(&[b"cup=C%p1%d,%p2%d;", b"el=end", b"el1=start", b"ed=area"]);
            fixture.with_tty(key, |tty| {
                tty.set_size(
                    Size {
                        width: 80,
                        height: 3,
                    },
                    Size::default(),
                );
            });
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .emulator()
                    .screen_resources(),
                80,
                3,
                0,
            );
            let mut context = DrawingContext::default();
            context.capture_drawing_state(&screen);
            *context.defaults_mut() = GRID_DEFAULT_CELL;
            clear_with(&mut context, Colour::Default);
            context
                .visible_rect_mut()
                .size = Size {
                width: 80,
                height: 3,
            };
            send(&fixture, key, TtyOutputCommand::Cursor(2, 1));

            send(&fixture, key, TtyOutputCommand::Command(ScreenOutputCommand::ClearCharacters(3), &context));
            send(&fixture, key, TtyOutputCommand::Command(ScreenOutputCommand::ClearScreen, &context));

            assert_eq!(bytes(&fixture, key), b"C1,2;C0,2;start\rarea");
        }

        /// Given mouse-mode changes, repeated requests emit no duplicate mode transitions.
        #[test]
        fn mouse_mode_transitions_are_cached() {
            let (fixture, key) = fixture(&[b"kmous=mouse"]);
            let mode = ScreenMode::CURSOR | ScreenMode::MOUSE_BUTTON;

            send(&fixture, key, TtyOutputCommand::Mode(mode, None));
            send(&fixture, key, TtyOutputCommand::Mode(mode, None));
            send(&fixture, key, TtyOutputCommand::Mode(ScreenMode::CURSOR, None));

            assert_eq!(
                bytes(&fixture, key),
                b"\x1b[?1006l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006h\x1b[?1000h\x1b[?1002h\x1b[?1006l\x1b[?1000l\x1b[?1002l\x1b[?1003l"
            );
        }
    }

    mod accounting {
        use crate::client::test_support::ClientFixture;
        use crate::tty::test_support::tty_state;
        use crate::tty::{TtyFlags, TtyOutputCommand};
        use std::fs::{File, OpenOptions};
        use std::io::{Read, Seek, SeekFrom};

        /// A seekable output log stored under the crate's disposable test directory.
        fn output_log() -> File {
            let directory = soma_test_harness::repo_root().join("_ref/tmp");
            std::fs::create_dir_all(&directory).expect("create output pin directory");
            let path = directory.join(format!("tty-output-pin-{}.log", std::process::id()));
            let mut options = OpenOptions::new();
            options
                .create_new(true)
                .read(true)
                .write(true);
            let file = options
                .open(&path)
                .expect("open output pin");
            std::fs::remove_file(path).expect("unlink owned output pin");
            file
        }

        /// Given raw bytes including NUL and non-UTF-8, when queued, then all bytes are accounted and logged.
        #[test]
        fn queued_bytes_are_written_and_logged_without_string_truncation() {
            // Given
            let fixture = ClientFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            let clients = fixture.borrow();
            let mut log = output_log();
            tty_state::set_tty_log(
                clients.tty(),
                Some(
                    log.try_clone()
                        .expect("clone output log"),
                ),
            );
            let bytes = b"first\0\xffsecond";
            // When
            clients
                .output()
                .send(key, TtyOutputCommand::Bytes(bytes));
            // Then
            let counts = clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                (client.written(), client.discarded())
            });
            assert_eq!(counts, (bytes.len(), 0), "queued accounting changed");
            assert_eq!(fixture.with_tty(key, |tty| tty.output_len()), bytes.len(), "queued byte count changed");
            log.seek(SeekFrom::Start(0))
                .expect("rewind output log");
            let mut logged = Vec::new();
            log.read_to_end(&mut logged)
                .expect("read output log");
            assert_eq!(logged, bytes, "file logging must retain NUL and non-UTF-8 bytes");
        }

        /// Given blocked output and a borrowed log, when bytes arrive, then only the terminal discard count changes.
        #[test]
        fn blocked_bytes_never_touch_client_accounting_or_logs() {
            // Given
            let fixture = ClientFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            let clients = fixture.borrow();
            fixture.with_tty(key, |tty| tty.insert_flags(TtyFlags::BLOCK));
            // When: an attempted file-log borrow would panic while this borrow is held.
            {
                let tty_state = clients.tty();
                let _log = tty_state::tty_log(tty_state).borrow_mut();
                clients
                    .output()
                    .send(key, TtyOutputCommand::Bytes(b"discarded\0\xff"));
            }
            // Then
            let counts = clients.with_clients(|clients| {
                let client = clients
                    .client(key)
                    .unwrap();
                (client.written(), client.discarded())
            });
            assert_eq!(counts, (0, 0), "blocked bytes reached client accounting");
            assert_eq!(fixture.with_tty(key, |tty| tty.output_len()), 0, "blocked bytes were queued");
            clients
                .output()
                .send(key, TtyOutputCommand::BlockExpired);
            assert_eq!(
                clients.with_clients(|clients| clients
                    .client(key)
                    .unwrap()
                    .discarded()),
                11,
                "terminal discard count changed"
            );
        }

        /// Given a borrowed file log, when output reaches it, then queueing and written accounting already happened.
        #[test]
        fn queue_and_written_accounting_precede_file_logging() {
            // Given
            let fixture = ClientFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            let clients = fixture.borrow();
            // When
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let tty_state = clients.tty();
                let _log = tty_state::tty_log(tty_state).borrow_mut();
                clients
                    .output()
                    .send(key, TtyOutputCommand::Bytes(b"ordered"));
            }));
            // Then
            assert!(result.is_err(), "file log was not borrowed at the original logging boundary");
            assert_eq!(fixture.with_tty(key, |tty| tty.output_len()), 7, "file logging preceded queueing");
            let written = clients.with_clients(|clients| {
                clients
                    .client(key)
                    .unwrap()
                    .written()
            });
            assert_eq!(written, 7, "file logging preceded written accounting");
        }
    }

    mod drawing_capture {
        use crate::client::test_support::ClientFixture;
        use crate::emulator::drawing_source::DrawingSource;
        use crate::emulator::screen::Screen;
        use crate::emulator::screen_output::CellStyle;
        use crate::emulator::screen_write::drawing_screen::DrawingScreen;
        use crate::emulator::test_support::grid::{view_set_cell, view_set_cells, view_set_padding};
        use crate::kernel::cell::{Cell, GRID_DEFAULT_CELL};
        use crate::kernel::colour::{AnsiColour, Colour};
        use crate::kernel::geometry::{Point, Size};
        use crate::text::utf8::Utf8Char;
        use crate::tty::TtyOutputCommand;
        use crate::tty::test_support::{term_caps, tty};

        /// Given a linked status cell, when drawn from a capture, then its OSC 8 bytes match the live screen.
        #[test]
        fn status_capture_draws_like_the_live_screen() {
            // Given
            let fixture = ClientFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            let extended_keys = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            let globals = fixture
                .mux()
                .globals();
            globals
                .global_options()
                .borrow_mut()
                .set_default(extended_keys, None);
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .emulator()
                    .screen_resources(),
                20,
                1,
                0,
            );
            let links = screen
                .hyperlinks()
                .unwrap();
            let link = links
                .put(b"https://example.test/status", Some(b"status"))
                .unwrap();
            view_set_cell(
                screen.grid_mut(),
                0,
                0,
                &Cell {
                    character: Utf8Char::from_byte(b'S'),
                    link: Some(link),
                    ..GRID_DEFAULT_CELL
                },
            );
            let drawing = DrawingScreen::capture(&screen, 0, 0);
            let hyperlinks = screen
                .hyperlinks()
                .cloned();
            let style = CellStyle::default().with_hyperlinks(hyperlinks.as_ref());
            let mut outputs = Vec::new();

            // When
            for (source, style) in [(&screen as &dyn DrawingSource, None), (&drawing, Some(style))] {
                fixture.with_tty(key, |tty| {
                    *tty = tty::new();
                    tty.set_client_identity(
                        fixture
                            .borrow()
                            .root(),
                        key,
                    );
                    let mut term = Box::new(term_caps::unregistered(b"test"));
                    for capability in [
                        b"cup=\x1b[%i%p1%d;%p2%dH".as_slice(),
                        b"sgr0=\x1b[0m",
                        b"el=\x1b[K",
                        b"Hls=\x1b]8;id=%p1%s;%p2%s\x1b\\\\",
                    ] {
                        term.apply(capability, false);
                    }
                    tty.install_term(term);
                    tty.set_size(
                        Size {
                            width: 20,
                            height: 3,
                        },
                        tty.cell_pixels(),
                    );
                });
                fixture
                    .borrow()
                    .output()
                    .send(
                        key,
                        TtyOutputCommand::DrawLine {
                            screen: source,
                            source: Point {
                                x: 0,
                                y: 0,
                            },
                            count: 20,
                            destination: Point {
                                x: 0,
                                y: 2,
                            },
                            style,
                        },
                    );
                outputs.push(fixture.bytes(key));
            }

            // Then
            assert_eq!(outputs[0], outputs[1], "status capture changed the terminal bytes");
            let open_link = b"\x1b]8;id=tmux1;https://example.test/status\x1b\\";
            assert!(
                outputs[0]
                    .windows(open_link.len())
                    .any(|bytes| bytes == open_link),
                "live status drawing did not emit its hyperlink: {:?}",
                outputs[0]
            );
        }

        /// Given a line with ASCII, a wide character and colour, when captured, then drawing emits the live bytes.
        #[test]
        fn capture_draws_like_the_live_screen() {
            // Given
            let fixture = ClientFixture::new();
            let key = fixture.terminal_client(b"tty-deadline-test");
            let extended_keys = crate::config::options::OptionDef::find(b"extended-keys").unwrap();
            let globals = fixture
                .mux()
                .globals();
            let options = globals.global_options();
            options
                .borrow_mut()
                .set_default(extended_keys, None);
            let mut screen = Screen::default();
            screen.init(
                fixture
                    .emulator()
                    .screen_resources(),
                20,
                3,
                0,
            );
            let grid = screen.grid_mut();
            view_set_cells(grid, 0, 1, &GRID_DEFAULT_CELL, b"a");
            view_set_cell(
                grid,
                1,
                1,
                &Cell {
                    character: Utf8Char::from_parts("世".as_bytes(), 2),
                    ..GRID_DEFAULT_CELL
                },
            );
            view_set_padding(grid, 2, 1, Colour::Default);
            view_set_cell(
                grid,
                3,
                1,
                &Cell {
                    character: Utf8Char::from_byte(b'R'),
                    foreground: Colour::Basic(AnsiColour::Red),
                    ..GRID_DEFAULT_CELL
                },
            );
            let drawing = DrawingScreen::capture(&screen, 1, 1);
            let mut outputs = Vec::new();

            // When
            for source in [&screen as &dyn DrawingSource, &drawing] {
                fixture
                    .borrow()
                    .with_clients_mut(|clients| {
                        clients
                            .client_mut(key)
                            .unwrap()
                            .mark_utf8();
                    });
                fixture.with_tty(key, |tty| {
                    *tty = tty::new();
                    tty.set_client_identity(
                        fixture
                            .borrow()
                            .root(),
                        key,
                    );
                    let mut term = Box::new(term_caps::unregistered(b"test"));
                    for capability in [
                        b"cup=\x1b[%i%p1%d;%p2%dH".as_slice(),
                        b"setaf=\x1b[3%p1%dm",
                        b"sgr0=\x1b[0m",
                        b"el=\x1b[K",
                        b"colors=8",
                    ] {
                        term.apply(capability, false);
                    }
                    tty.install_term(term);
                    tty.set_size(
                        Size {
                            width: 20,
                            height: 3,
                        },
                        tty.cell_pixels(),
                    );
                });
                let output = fixture
                    .borrow()
                    .output();
                output.send(
                    key,
                    TtyOutputCommand::DrawLine {
                        screen: source,
                        source: Point {
                            x: 0,
                            y: 1,
                        },
                        count: 20,
                        destination: Point {
                            x: 0,
                            y: 1,
                        },
                        style: None,
                    },
                );
                outputs.push(fixture.bytes(key));
            }

            // Then
            assert_eq!(outputs[0], outputs[1], "captured drawing changed the terminal bytes");
            assert!(
                outputs[0]
                    .windows("a世".len())
                    .any(|bytes| bytes == "a世".as_bytes()),
                "live drawing did not emit the wide character: {:?}",
                outputs[0]
            );
            assert!(
                outputs[0]
                    .windows(5)
                    .any(|bytes| bytes == b"\x1b[31m"),
                "live drawing did not emit red: {:?}",
                outputs[0]
            );
        }
    }

    mod client_view_values {
        use super::super::Client;
        use crate::kernel::colour::{Colour, ThemeColour};
        use crate::kernel::theme::ClientTheme;

        #[test]
        fn default_matches_empty_client_terminal_values() {
            let client = Client::empty();

            assert_eq!(client.redraw, 0);
            assert_eq!(client.theme(), ClientTheme::THEME_UNKNOWN);
            assert_eq!(client.theme_colours(), &[Colour::Default; ThemeColour::COUNT]);
            assert_eq!(client.format_cycle_deadline_order(), None);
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
        use crate::tty::test_support::term_caps;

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
                    let mut term = Box::new(term_caps::unregistered(b"colour"));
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
    use crate::client::ClientView;
    use crate::client::file::ClientFiles;
    use crate::client::test_support::ClientFixture;
    use soma_tmux_ipc::MessageType;

    mod visible_flags {
        use super::ClientFixture;
        use crate::kernel::client_flags::ClientFlags;

        /// Given only internal flags, when rendered for users, then no label or separator is emitted.
        #[test]
        fn internal_flags_produce_an_empty_description() {
            // Given
            let fixture = ClientFixture::new();
            let key = fixture.client_with(b"flags", ClientFlags::EXIT, None);
            // When
            let flags = fixture
                .borrow()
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
        let fixture = ClientFixture::new();
        let initial = ClientFlags::ATTACHED
            | ClientFlags::CONTROL
            | ClientFlags::CONTROL_PAUSE_AFTER
            | ClientFlags::READ_ONLY
            | ClientFlags::UTF8;
        let key = fixture.client_with(b"flags", initial, None);
        let flags = fixture
            .borrow()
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
    fn client_flags_keep_wire_bits_and_unknown_bits() {
        assert_eq!(ClientFlags::TERMINAL.bits(), 0x1);
        assert_eq!(ClientFlags::REDRAW_SCROLLBARS.bits(), 0x80000000);
        assert_eq!(ClientFlags::NO_DETACH_ON_DESTROY.bits(), 0x8000000000);
        assert_eq!(ClientFlags::from_bits_retain(u64::MAX).bits(), u64::MAX);
    }

    mod registration {
        use super::*;

        /// Given raw names and selected flags/session, when registered, then only those values are committed.
        #[test]
        fn fixtures_preserve_empty_and_raw_names_without_attachment_effects() {
            // Given
            let fixture = ClientFixture::new();
            let session = fixture.session(b"fixture-session");
            let flags = ClientFlags::CONTROL | ClientFlags::READ_ONLY;
            for name in [b"".as_slice(), b"client-\xff"] {
                for session in [None, Some(session)] {
                    // When
                    let key = fixture.client_with(name, flags, session);

                    // Then
                    fixture
                        .borrow()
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
            let fixture = ClientFixture::new();
            let first = fixture.session(b"first");
            let second = fixture.session(b"second");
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
            let fixture = ClientFixture::new();
            let key = fixture.client(b"output-\xff");
            let view = ClientView::new(fixture.borrow(), key);
            view.update(|client| {
                client.mark_attached(true);
                client.request_redraw_of(
                    ClientFlags::ALL_REDRAW | ClientFlags::REDRAW_SCROLLBARS | ClientFlags::STATUS_FORCE,
                );
            });

            assert_eq!(
                fixture
                    .borrow()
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

        /// Exec sends the command followed by the selected default shell as two literal wire strings.
        #[test]
        fn exec_frame_preserves_command_and_default_shell() {
            use std::os::unix::net::UnixStream;

            crate::runtime::test_support::run_local(|| async {
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                crate::config::test_support::install_non_command_defaults(
                    clients
                        .mux()
                        .globals(),
                );
                let globals = clients
                    .mux()
                    .globals();
                globals
                    .global_session_options()
                    .borrow_mut()
                    .set_string(b"default-shell", b"/bin/sh", false);
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = transport.connect(clients, socket.into());
                let view = ClientView::new(clients, key);
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                view.exec(b"cmd");

                tokio::time::timeout(Duration::from_secs(2), transport.flush_outbound(peer_id))
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    read_exit_frame(&mut peer),
                    (u32::from(MessageType::MSG_EXEC), b"cmd\0/bin/sh\0".to_vec())
                );
            })
            .unwrap();
        }

        /// Given a connected client, when attachment is acknowledged, then MSG_READY has no payload.
        #[test]
        fn ready_frame_has_no_payload() {
            use std::os::unix::net::UnixStream;

            crate::runtime::test_support::run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = transport.connect(clients, socket.into());
                let view = ClientView::new(clients, key);
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                // When
                view.send_ready()
                    .unwrap();
                tokio::time::timeout(Duration::from_secs(2), transport.flush_outbound(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_READY), Vec::new()));
            })
            .unwrap();
        }

        /// A write to remote stdout keeps the explicit path tail, even though fd already selects stdout.
        #[test]
        fn write_stdout_open_frame_includes_the_literal_path() {
            use std::os::unix::net::UnixStream;

            crate::runtime::test_support::run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = transport.connect(clients, socket.into());
                let view = ClientView::new(clients, key);
                assert!(!view.read(|client| {
                    client
                        .flags()
                        .intersects(ClientFlags::ATTACHED | ClientFlags::CONTROL)
                }));
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                // When
                ClientFiles::new(clients).write(
                    Some(key),
                    b"-",
                    rustix::fs::OFlags::APPEND,
                    b"raw\0\xff",
                    false,
                );
                tokio::time::timeout(Duration::from_secs(2), transport.flush_outbound(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                let (kind, payload) = read_exit_frame(&mut peer);
                let mut expected = [3_i32.to_ne_bytes(), 1_i32.to_ne_bytes(), 0x400_i32.to_ne_bytes()].concat();
                expected.extend_from_slice(b"-\0");
                assert_eq!(kind, u32::from(MessageType::MSG_WRITE_OPEN));
                assert_eq!(payload, expected);
            })
            .unwrap();
        }

        /// Persistent stdout opens omit the path entirely, unlike writes to the literal path `-`.
        #[test]
        fn print_stdout_open_frame_has_no_path_tail() {
            use crate::client::file::FileOutput;
            use std::os::unix::net::UnixStream;

            crate::runtime::test_support::run_local(|| async {
                // Given
                let mut fixture = ClientFixture::new();
                let (clients, transport) = fixture.split();
                let (socket, mut peer) = UnixStream::pair().unwrap();
                peer.set_nonblocking(true)
                    .unwrap();
                let key = transport.connect(clients, socket.into());
                let view = ClientView::new(clients, key);
                let peer_id = view
                    .read(Client::peer_id)
                    .unwrap();

                // When
                ClientFiles::new(clients).print_file_bytes(key, FileOutput::Stdout, b"raw\0\xff");
                tokio::time::timeout(Duration::from_secs(2), transport.flush_outbound(peer_id))
                    .await
                    .unwrap()
                    .unwrap();

                // Then
                let expected = [1_i32.to_ne_bytes(), 1_i32.to_ne_bytes(), 0_i32.to_ne_bytes()].concat();
                assert_eq!(read_exit_frame(&mut peer), (u32::from(MessageType::MSG_WRITE_OPEN), expected));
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
            let fixture = ClientFixture::new();
            let mut client = Client::empty();
            assert!(
                client
                    .set_key_table(
                        KeyTableRef::lookup(
                            fixture
                                .borrow()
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
            let fixture = ClientFixture::new();
            let clients = fixture.borrow();
            let mux = fixture.mux();
            let globals = mux.globals();
            let session = fixture.session(b"repeat");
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
                        fixture
                            .emulator()
                            .characters(),
                        b"timing",
                        key,
                        None,
                        repeatable,
                        Some(crate::queue::test_support::empty_command_list(
                            clients
                                .queue()
                                .list_groups(),
                            mux.widths(),
                        )),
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
                let repeat = fixture
                    .mux_fixture()
                    .options(owner)
                    .number(b"repeat-time") as u32;
                let initial = fixture
                    .mux_fixture()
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
            let fixture = ClientFixture::new();
            let session = fixture.session(b"paste");
            let globals = fixture
                .mux()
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
            let threshold = fixture
                .mux_fixture()
                .options(OptionOwner::Session(session))
                .number(b"assume-paste-time");
            assert!(!client.is_assume_paste(fixture.borrow(), threshold), "bracket paste became assumed paste");
            client
                .flags
                .remove(ClientFlags::BRACKET_PASTING);
            assert!(
                !client.is_assume_paste(fixture.borrow(), threshold),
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
}
