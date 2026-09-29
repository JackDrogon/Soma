use crate::app::core::{CoreHandle, CoreState};
use crate::app::log::LogBytes;
use crate::app::server::{marked_pane_state, server_check_marked, server_clients};
pub use crate::app::server_client::Client;
use crate::command::cmd::{CmdError, cmd_mouse_pane, cmd_mouse_window};
use crate::environment::Environment;
use crate::mux::model::{ModelRegistry, PaneKey, SessionKey, WinLinkKey, WindowKey};
pub use crate::mux::session::Session;
use crate::mux::session::{
    session_alive, session_find, session_find_by_id_str, session_has, sessions_first, sessions_next,
};

pub use crate::mux::window::{Pane, WinLink, Window};
use crate::mux::window::{
    window_find_by_id_str, window_find_string, window_has_pane, window_pane_at_index,
    window_pane_find_by_id_str, window_pane_find_down, window_pane_find_left, window_pane_find_right,
    window_pane_find_up, window_pane_last_first, window_pane_next_by_number, window_pane_previous_by_number,
    window_pane_tree_first, window_pane_tree_next, winlink_find_by_index, winlink_next_by_number,
    winlink_previous_by_number, winlinks_first, winlinks_last, winlinks_next,
};
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal};
use crate::platform::compat::strtonum::strtonum;
use crate::platform::fnmatch;
use crate::terminal::tty_keys::MouseEvent;
use bstr::{BString, ByteSlice};
use std::ffi::{CStr, c_char};
use std::fmt;
use std::ptr;

macro_rules! borrowed_c_str {
    ($pointer:expr $(,)?) => {
        CStr::from_ptr($pointer)
    };
}

use crate::command::cmd_queue::QueueItemId;
use crate::platform::libc_bindings::INT_MAX;
/// A resolved target: the session, winlink, window and pane a lookup found.
///
/// The objects are held by registry key, not address. A state kept across
/// commands (the marked pane, a queued item, an event payload) then reads
/// null once its object is freed, rather than a dangling address or a new
/// object that happens to reuse it.
#[derive(Copy, Clone)]
pub struct FindState {
    pub flags: FindFlags,
    model: Option<CoreHandle>,
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    window: Option<WindowKey>,
    pane: Option<PaneKey>,
    /// The window index; -1 when there is none, which is also what the spawn
    /// and link code this feeds reads as "none".
    pub index: i32,
}

impl Default for FindState {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl FindState {
    /// Nothing found and no flags: the all-zero state a calloc'ed or
    /// `memset` C structure started with. `index` is 0 here, not the -1 that
    /// [`cmd_find_clear_state`] uses for "no index".
    pub const EMPTY: Self = FindState {
        flags: FindFlags::empty(),
        model: None,
        session: None,
        winlink: None,
        window: None,
        pane: None,
        index: 0,
    };

    /// The object `key` names in the model registry, or null when there is no
    /// key or its object is freed.
    fn lookup<K, T>(&self, key: Option<K>, find: impl FnOnce(&ModelRegistry, K) -> Option<&T>) -> *mut T {
        let (Some(model), Some(key)) = (self.model, key) else {
            return ptr::null_mut();
        };
        // SAFETY: find states are only read on the server role thread while
        // its driver owns the core, and never inside a registry operation;
        // `find` only indexes the registry and the reference does not escape.
        unsafe {
            model.with_registry(|registry| match find(registry, key) {
                Some(object) => ptr::from_ref(object).cast_mut(),
                None => ptr::null_mut(),
            })
        }
    }

    /// Returns the stored session key without checking whether it still resolves.
    #[inline]
    pub(crate) fn session_key(&self) -> Option<SessionKey> {
        self.session
    }

    /// The session found, or null once it is freed.
    pub fn session(&self) -> *mut Session {
        self.lookup(self.session_key(), ModelRegistry::session)
    }

    /// Records the session found.
    pub fn set_session(&mut self, session: Option<&Session>) {
        self.session = None;
        if let Some(session) = session {
            self.session = session.key;
            self.model = session.model;
        }
    }

    /// Returns the stored winlink key without checking whether it still resolves.
    #[inline]
    pub(crate) fn winlink_key(&self) -> Option<WinLinkKey> {
        self.winlink
    }

    /// The winlink found, or null once it is freed.
    pub fn winlink(&self) -> *mut WinLink {
        self.lookup(self.winlink_key(), ModelRegistry::winlink)
    }

    /// Records the winlink found.
    pub fn set_winlink(&mut self, winlink: Option<&WinLink>) {
        self.winlink = None;
        if let Some(winlink) = winlink {
            self.winlink = winlink.key;
            self.model = Some(winlink.model);
        }
    }

    /// Returns the stored window key without checking whether it still resolves.
    #[inline]
    pub(crate) fn window_key(&self) -> Option<WindowKey> {
        self.window
    }

    /// The window found, or null once its storage is freed. A destroyed
    /// window whose panes are not freed yet still resolves, as its address
    /// did.
    pub fn window(&self) -> *mut Window {
        self.lookup(self.window_key(), ModelRegistry::window_storage)
    }

    /// Records the window found.
    pub fn set_window(&mut self, window: Option<&Window>) {
        self.window = None;
        if let Some(window) = window {
            self.window = window.key;
            self.model = window.model;
        }
    }

    /// Returns the stored pane key without checking whether it still resolves.
    #[inline]
    pub(crate) fn pane_key(&self) -> Option<PaneKey> {
        self.pane
    }

    /// The pane found, or null once it is freed.
    pub fn pane(&self) -> *mut Pane {
        self.lookup(self.pane_key(), ModelRegistry::pane)
    }

    /// Records the pane found.
    pub fn set_pane(&mut self, pane: Option<&Pane>) {
        self.pane = None;
        if let Some(pane) = pane {
            self.pane = pane.key;
            self.model = pane.model;
        }
    }
}

/// What a target names, which decides how a bare name is read (tmux
/// `enum cmd_find_type`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Pane,
    Window,
    Session,
}

bitflags::bitflags! {
    /// How a target is looked up (tmux `CMD_FIND_*`; the bit values are tmux's).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct FindFlags: u32 {
        /// Among equally good sessions, prefer one without clients.
        const PREFER_UNATTACHED = 0x1;
        /// Report no error when the lookup fails.
        const QUIET = 0x2;
        /// The target is a window index that need not exist yet.
        const WINDOW_INDEX = 0x4;
        /// Resolve relative to the marked pane, when there is one.
        const DEFAULT_MARKED = 0x8;
        /// Match the session name exactly (a leading `=`).
        const EXACT_SESSION = 0x10;
        /// Match the window name exactly (a leading `=`).
        const EXACT_WINDOW = 0x20;
        /// A failed lookup is not an error; implies [`FindFlags::QUIET`].
        const CAN_FAIL = 0x40;
    }
}

/// The names `cmd_find_target` logs the flags under, in tmux's order.
const FIND_FLAG_NAMES: [(FindFlags, &str); 7] = [
    (FindFlags::PREFER_UNATTACHED, "PREFER_UNATTACHED"),
    (FindFlags::QUIET, "QUIET"),
    (FindFlags::WINDOW_INDEX, "WINDOW_INDEX"),
    (FindFlags::DEFAULT_MARKED, "DEFAULT_MARKED"),
    (FindFlags::EXACT_SESSION, "EXACT_SESSION"),
    (FindFlags::EXACT_WINDOW, "EXACT_WINDOW"),
    (FindFlags::CAN_FAIL, "CANFAIL"),
];

/// Long window names and the short forms the window lookup reads.
const WINDOW_ALIASES: [(&[u8], &[u8]); 5] =
    [(b"{start}", b"^"), (b"{last}", b"!"), (b"{end}", b"$"), (b"{next}", b"+"), (b"{previous}", b"-")];

/// Long pane names and the short forms the pane lookup reads; the
/// `{...-of}` names have no short form.
const PANE_ALIASES: [(&[u8], &[u8]); 15] = [
    (b"{last}", b"!"),
    (b"{next}", b"+"),
    (b"{previous}", b"-"),
    (b"{top}", b"top"),
    (b"{bottom}", b"bottom"),
    (b"{left}", b"left"),
    (b"{right}", b"right"),
    (b"{top-left}", b"top-left"),
    (b"{top-right}", b"top-right"),
    (b"{bottom-left}", b"bottom-left"),
    (b"{bottom-right}", b"bottom-right"),
    (b"{up-of}", b"{up-of}"),
    (b"{down-of}", b"{down-of}"),
    (b"{left-of}", b"{left-of}"),
    (b"{right-of}", b"{right-of}"),
];

/// The directory a client target may leave off its tty (`_PATH_DEV`).
const DEV_DIRECTORY: &[u8] = b"/dev/";

/// A target string split into the session, window and pane it names.
#[derive(Debug, Default, PartialEq, Eq)]
struct TargetSpec {
    session: Option<BString>,
    window: Option<BString>,
    pane: Option<BString>,
    /// The window came after a `:`, so it cannot fall back to naming a session.
    window_only: bool,
    /// The pane came after a `.`, so it cannot fall back to naming a window.
    pane_only: bool,
    /// A leading `=` asked for the session name exactly.
    exact_session: bool,
    /// A leading `=` asked for the window name exactly.
    exact_window: bool,
}

impl TargetSpec {
    /// Splits `target` the way tmux does: `session:window.pane`, where the `.`
    /// is looked for after the `:` when there is one. A target with neither is
    /// read by its sigil (`$` session, `@` window, `%` pane), or else as `kind`.
    fn parse(target: &[u8], kind: TargetKind) -> Self {
        let mut spec = TargetSpec::default();

        // Step 1: split into parts.
        let (session, window, pane) = if let Some((session, rest)) = target.split_once_str(b":") {
            spec.window_only = true;
            match rest.split_once_str(b".") {
                Some((window, pane)) => {
                    spec.pane_only = true;
                    (Some(session), Some(window), Some(pane))
                }
                None => (Some(session), Some(rest), None),
            }
        } else if let Some((window, pane)) = target.split_once_str(b".") {
            spec.pane_only = true;
            (None, Some(window), Some(pane))
        } else {
            match (target.first(), kind) {
                (Some(b'$'), _) => (Some(target), None, None),
                (Some(b'@'), _) => (None, Some(target), None),
                (Some(b'%'), _) => (None, None, Some(target)),
                (_, TargetKind::Session) => (Some(target), None, None),
                (_, TargetKind::Window) => (None, Some(target), None),
                (_, TargetKind::Pane) => (None, None, Some(target)),
            }
        };

        // Step 2: a leading `=` asks for an exact name; then an empty part
        // names nothing, and a long name becomes the short form it stands for.
        let session = session.map(|name| match name.strip_prefix(b"=") {
            Some(name) => {
                spec.exact_session = true;
                name
            }
            None => name,
        });
        let window = window.map(|name| match name.strip_prefix(b"=") {
            Some(name) => {
                spec.exact_window = true;
                name
            }
            None => name,
        });
        spec.session = session.and_then(|name| target_part(name, &[]));
        spec.window = window.and_then(|name| target_part(name, &WINDOW_ALIASES));
        spec.pane = pane.and_then(|name| target_part(name, &PANE_ALIASES));
        spec
    }
}

/// One non-empty part of a target, with a long name replaced by its alias.
fn target_part(name: &[u8], aliases: &[(&[u8], &[u8])]) -> Option<BString> {
    if name.is_empty() {
        return None;
    }
    let name = aliases
        .iter()
        .find(|(long, _)| *long == name)
        .map_or(name, |(_, short)| *short);
    Some(BString::from(name))
}

/// The count after a leading `+` or `-` in a relative target: 1 when there
/// is none, `None` when it is not a number from 1 to `INT_MAX`.
fn relative_count(digits: &[u8]) -> Option<i32> {
    if digits.is_empty() {
        return Some(1);
    }
    let count = strtonum(digits, 1, INT_MAX.into()).ok()?;
    // Bounded by `INT_MAX` just above.
    Some(count as i32)
}

/// An index from 0 to `INT_MAX`, or `None` when `name` is not one.
fn target_index(name: &[u8]) -> Option<i32> {
    let index = strtonum(name, 0, INT_MAX.into()).ok()?;
    // Bounded by `INT_MAX` just above.
    Some(index as i32)
}

/// A client target without the `:` that may end it.
fn client_target_name(target: &[u8]) -> &[u8] {
    target
        .strip_suffix(b":")
        .unwrap_or(target)
}

/// Whether `target` names a client: by its name, its tty, or its tty
/// without the leading `/dev/`.
fn client_target_matches(target: &[u8], name: &[u8], ttyname: &[u8]) -> bool {
    if target == name {
        return true;
    }
    if ttyname.is_empty() {
        return false;
    }
    target == ttyname || ttyname.strip_prefix(DEV_DIRECTORY) == Some(target)
}

/// A pointer the way C's `%p` prints it: `(nil)` when null.
struct CPointer<T>(*const T);

impl<T> fmt::Display for CPointer<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self
            .0
            .is_null()
        {
            formatter.write_str("(nil)")
        } else {
            write!(formatter, "{:p}", self.0)
        }
    }
}

/// How a search for the one session or window a name matches ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NameMatch {
    Unmatched,
    Unique,
    Ambiguous,
}

/// A lookup that named nothing; any error has been reported already.
struct TargetNotFound;

/// The pane `client` runs inside: the one on its tty, or else the one its
/// `TMUX_PANE` names.
unsafe fn cmd_find_inside_pane(client: Option<&Client>) -> *mut Pane {
    let Some(client) = client else {
        return ptr::null_mut();
    };
    let (core, _) = client.registry_identity();
    let mut pane = window_pane_tree_first();
    while !pane.is_null() {
        if crate::mux::window::window_pane_fd(pane).is_some()
            && (*pane)
                .tty
                .as_slice()
                == client.tty_name()
        {
            break;
        }
        pane = window_pane_tree_next(pane);
    }
    if pane.is_null() {
        let environment: &Environment = &client.environ;
        if let Some(value) = environment
            .find(b"TMUX_PANE")
            .and_then(|entry| entry.value())
        {
            pane = window_pane_find_by_id_str(
                core.state(),
                build_c_string_or_fatal(|output| output.bytes(&value)).as_ptr(),
            );
        }
    }
    if !pane.is_null() {
        crate::log_debug!(
            "cmd_find_inside_pane: got pane %{} ({})",
            (*pane)
                .id
                .get(),
            LogBytes::new(
                (*pane)
                    .tty
                    .as_slice()
            ),
        );
    }
    pane
}

/// Whether `client` was active more recently than `than`; any client beats none.
fn cmd_find_client_better(client: &Client, than: Option<&Client>) -> bool {
    let Some(than) = than else {
        return true;
    };
    let (active, other) = (&client.activity_time, &than.activity_time);
    (active.tv_sec, active.tv_usec) > (other.tv_sec, other.tv_usec)
}

/// The most recently active client attached to `s`, or to any session when
/// nothing is attached to `s`.
pub unsafe fn cmd_find_best_client(mut s: *mut Session) -> *mut Client {
    if (*s).attached == 0 {
        s = ptr::null_mut();
    }
    let mut best: *mut Client = ptr::null_mut();
    for candidate in server_clients!(snapshot) {
        let attached_to = (*candidate).session();
        let newer = cmd_find_client_better(&*candidate, best.as_ref());
        if !attached_to.is_null() && (s.is_null() || attached_to == s) && newer {
            best = candidate;
        }
    }
    best
}

/// Whether `session` is a better pick than `than`: unattached first when
/// `flags` prefer it, then the more recently active; any session beats none.
fn cmd_find_session_better(session: &Session, than: Option<&Session>, flags: FindFlags) -> bool {
    let Some(than) = than else {
        return true;
    };
    if flags.contains(FindFlags::PREFER_UNATTACHED) {
        let than_attached = than.attached != 0;
        let attached = session.attached != 0;
        if than_attached && !attached {
            return true;
        } else if !than_attached && attached {
            return false;
        }
    }
    let (active, other) = (&session.activity_time, &than.activity_time);
    (active.tv_sec, active.tv_usec) > (other.tv_sec, other.tv_usec)
}

/// Whether `s` is alive and has a current window with an active pane.
unsafe fn cmd_find_session_valid(session_pointer: *mut Session) -> bool {
    if session_alive(session_pointer) == 0 {
        return false;
    }
    let session = &*session_pointer;
    let winlink_pointer = session.current();
    let Some(winlink) = winlink_pointer.as_ref() else {
        return false;
    };
    let window_pointer = winlink.window();
    let Some(window) = window_pointer.as_ref() else {
        return false;
    };
    let pane_pointer = window.active();
    !pane_pointer.is_null()
}

/// The best valid session among `candidates`, or among all sessions when
/// there is no list to choose from.
unsafe fn cmd_find_best_session(candidates: Option<&[*mut Session]>, flags: FindFlags) -> *mut Session {
    crate::log_debug!("cmd_find_best_session: {} sessions to try", candidates.map_or(0, <[_]>::len),);
    let mut best: *mut Session = ptr::null_mut();
    let mut consider = |s: *mut Session| {
        if cmd_find_session_valid(s) && cmd_find_session_better(&*s, best.as_ref(), flags) {
            best = s;
        }
    };
    match candidates {
        Some(candidates) => candidates
            .iter()
            .copied()
            .for_each(&mut consider),
        None => {
            let mut s = sessions_first();
            while !s.is_null() {
                consider(s);
                s = sessions_next(s);
            }
        }
    }
    best
}

/// Points `state` at the best session holding its window, and at its winlink.
unsafe fn cmd_find_best_session_with_window(state: &mut FindState) -> bool {
    let window_pointer = state.window();
    let window = &*window_pointer;
    let window_id = window.id;
    let window_id = window_id.get();
    crate::log_debug!("cmd_find_best_session_with_window: window is @{window_id}");
    let mut holding = Vec::new();
    let mut session_pointer = sessions_first();
    while !session_pointer.is_null() {
        if session_has(session_pointer, window_pointer) != 0 {
            holding.push(session_pointer);
        }
        session_pointer = sessions_next(session_pointer);
    }
    if holding.is_empty() {
        return false;
    }
    let session = cmd_find_best_session(Some(&holding), state.flags);
    state.set_session(session.as_ref());
    !session.is_null() && cmd_find_best_winlink_with_window(state)
}

/// Points `state` at the winlink of its session showing its window,
/// preferring the current one.
unsafe fn cmd_find_best_winlink_with_window(state: &mut FindState) -> bool {
    let window_pointer = state.window();
    let window = &*window_pointer;
    let window_id = window.id;
    let window_id = window_id.get();
    crate::log_debug!("cmd_find_best_winlink_with_window: window is @{window_id}");
    let session_pointer = state.session();
    let session = &*session_pointer;
    let current_winlink_pointer = session.current();
    let mut found = ptr::null_mut();
    if let Some(current_winlink) = current_winlink_pointer.as_ref()
        && current_winlink.window() == window_pointer
    {
        found = current_winlink_pointer;
    } else {
        let mut winlink_pointer = winlinks_first(&raw mut (*session_pointer).windows);
        while !winlink_pointer.is_null() {
            let winlink = &*winlink_pointer;
            if winlink.window() == window_pointer {
                found = winlink_pointer;
                break;
            }
            winlink_pointer = winlinks_next(winlink_pointer);
        }
    }
    let Some(found) = found.as_ref() else {
        return false;
    };
    state.set_winlink(Some(found));
    state.index = found.idx;
    true
}

/// Takes the window and index from the state's winlink.
unsafe fn cmd_find_use_winlink(state: &mut FindState) {
    let winlink = &*state.winlink();
    let window = &*winlink.window();
    state.index = winlink.idx;
    state.set_window(Some(window));
}

/// Points `state` at the one session whose name `matches`; none or several
/// leave it alone.
unsafe fn cmd_find_match_session(state: &mut FindState, matches: impl Fn(&[u8]) -> bool) -> NameMatch {
    let mut found: *mut Session = ptr::null_mut();
    let mut s = sessions_first();
    while !s.is_null() {
        if matches(
            (*s).name
                .as_slice(),
        ) {
            if !found.is_null() {
                return NameMatch::Ambiguous;
            }
            found = s;
        }
        s = sessions_next(s);
    }
    let Some(found) = found.as_ref() else {
        return NameMatch::Unmatched;
    };
    state.set_session(Some(found));
    NameMatch::Unique
}

/// Points `state` at the one winlink of its session whose window name
/// `matches`. Several matches leave the winlink at the first and none leave
/// it unset, as tmux did.
unsafe fn cmd_find_match_winlink(state: &mut FindState, matches: impl Fn(&[u8]) -> bool) -> NameMatch {
    state.set_winlink(None);
    let session_pointer = state.session();
    let mut winlink_pointer = winlinks_first(&raw mut (*session_pointer).windows);
    while !winlink_pointer.is_null() {
        let winlink = &*winlink_pointer;
        let window = &*winlink.window();
        if matches(&window.name) {
            let found = state.winlink();
            if !found.is_null() {
                return NameMatch::Ambiguous;
            }
            state.set_winlink(Some(winlink));
        }
        winlink_pointer = winlinks_next(winlink_pointer);
    }
    let found = state.winlink();
    if found.is_null() {
        return NameMatch::Unmatched;
    }
    cmd_find_use_winlink(state);
    NameMatch::Unique
}

/// Whether `pattern` matches `name` as an `fnmatch(3)` pattern.
fn cmd_find_pattern_matches(pattern: &[u8], name: &[u8]) -> bool {
    fnmatch::matches(pattern, name, false)
}

/// Finds the session `name` names: by id, full name, client, then the one
/// session it is a prefix of or matches as a pattern.
unsafe fn cmd_find_get_session(core: &CoreState, state: &mut FindState, name: &[u8]) -> bool {
    crate::log_debug!("cmd_find_get_session: {}", LogBytes(name));
    if name.starts_with(b"$") {
        let session = session_find_by_id_str(core, name);
        state.set_session(session.as_ref());
        return !session.is_null();
    }
    let session = session_find(core, name);
    state.set_session(session.as_ref());
    if !session.is_null() {
        return true;
    }
    let c_name = build_c_string_or_fatal(|output| output.bytes(name));
    let client = cmd_find_client(None, c_name.as_ptr(), true);
    if let Some(client) = client.as_ref()
        && !client
            .session()
            .is_null()
    {
        state.set_session(
            client
                .session()
                .as_ref(),
        );
        return true;
    }
    if state
        .flags
        .contains(FindFlags::EXACT_SESSION)
    {
        return false;
    }
    match cmd_find_match_session(state, |candidate| candidate.starts_with(name)) {
        NameMatch::Unique => return true,
        NameMatch::Ambiguous => return false,
        NameMatch::Unmatched => {}
    }
    cmd_find_match_session(state, |candidate| cmd_find_pattern_matches(name, candidate)) == NameMatch::Unique
}

/// Finds the window `name` names: by id, in the current session, or (unless
/// `only`) as a session meaning its current window.
unsafe fn cmd_find_get_window(
    core: &CoreState,
    state: &mut FindState,
    current: &FindState,
    name: &[u8],
    only: bool,
) -> bool {
    crate::log_debug!("cmd_find_get_window: {}", LogBytes(name));
    if name.starts_with(b"@") {
        let c_name = build_c_string_or_fatal(|output| output.bytes(name));
        let window = window_find_by_id_str(core, c_name.as_ptr());
        state.set_window(window.as_ref());
        return !window.is_null() && cmd_find_best_session_with_window(state);
    }
    // Not an ID, so look in the current session.
    let current_session = current.session();
    state.set_session(current_session.as_ref());
    if cmd_find_get_window_with_session(core, state, name) {
        return true;
    }
    if !only && cmd_find_get_session(core, state, name) {
        let session = &*state.session();
        let winlink_pointer = session.current();
        let winlink = &*winlink_pointer;
        let window = &*winlink.window();
        state.set_winlink(Some(winlink));
        state.set_window(Some(window));
        if !state
            .flags
            .contains(FindFlags::WINDOW_INDEX)
        {
            state.index = winlink.idx;
        }
        return true;
    }
    false
}

/// Finds the window `name` names in the state's session: by id, relative
/// (`+n`, `-n`), special (`!`, `^`, `$`), index, then exact name, the one
/// prefix and the one pattern match. `=` (exact) skips the relative, special
/// and inexact forms.
unsafe fn cmd_find_get_window_with_session(core: &CoreState, state: &mut FindState, name: &[u8]) -> bool {
    crate::log_debug!("cmd_find_get_window_with_session: {}", LogBytes(name),);
    let text = name;
    let flags = state.flags;
    let exact = flags.contains(FindFlags::EXACT_WINDOW);
    let session_pointer = state.session();
    let current_winlink = {
        let session = &*session_pointer;
        session.current()
    };
    state.set_winlink(current_winlink.as_ref());
    let current_winlink_ref = &*current_winlink;
    let current_window = &*current_winlink_ref.window();
    state.set_window(Some(current_window));

    if text.starts_with(b"@") {
        let c_name = build_c_string_or_fatal(|output| output.bytes(name));
        let window = window_find_by_id_str(core, c_name.as_ptr());
        state.set_window(window.as_ref());
        if window.is_null() || session_has(session_pointer, window) == 0 {
            return false;
        }
        return cmd_find_best_winlink_with_window(state);
    }

    if !exact
        && let Some((&sign, digits)) = text.split_first()
        && (sign == b'+' || sign == b'-')
    {
        let Some(count) = relative_count(digits) else {
            return false;
        };
        let current = current_winlink_ref.idx;
        if state
            .flags
            .contains(FindFlags::WINDOW_INDEX)
        {
            // An index that need not exist yet, but must fit an int.
            let index = if sign == b'+' {
                current.checked_add(count)
            } else {
                (count <= current).then(|| current - count)
            };
            let Some(index) = index else {
                return false;
            };
            state.index = index;
            return true;
        }
        let winlink = if sign == b'+' {
            winlink_next_by_number(current_winlink, session_pointer, count)
        } else {
            winlink_previous_by_number(current_winlink, session_pointer, count)
        };
        state.set_winlink(winlink.as_ref());
        if !winlink.is_null() {
            cmd_find_use_winlink(state);
            return true;
        }
    }

    if !exact {
        let special = match text {
            b"!" => {
                let session = &*session_pointer;
                Some(session.last_link())
            }
            b"^" => Some(winlinks_first(&raw mut (*session_pointer).windows)),
            b"$" => Some(winlinks_last(&raw mut (*session_pointer).windows)),
            _ => None,
        };
        if let Some(winlink) = special {
            state.set_winlink(winlink.as_ref());
            if winlink.is_null() {
                return false;
            }
            cmd_find_use_winlink(state);
            return true;
        }
    }

    if !text.starts_with(b"+")
        && !text.starts_with(b"-")
        && let Some(index) = target_index(text)
    {
        let winlink = winlink_find_by_index(&raw mut (*session_pointer).windows, index);
        state.set_winlink(winlink.as_ref());
        if !winlink.is_null() {
            cmd_find_use_winlink(state);
            return true;
        }
        if state
            .flags
            .contains(FindFlags::WINDOW_INDEX)
        {
            state.index = index;
            return true;
        }
    }

    match cmd_find_match_winlink(state, |window_name| window_name == name) {
        NameMatch::Unique => return true,
        NameMatch::Ambiguous => return false,
        NameMatch::Unmatched if exact => return false,
        NameMatch::Unmatched => {}
    }
    match cmd_find_match_winlink(state, |window_name| window_name.starts_with(text)) {
        NameMatch::Unique => return true,
        NameMatch::Ambiguous => return false,
        NameMatch::Unmatched => {}
    }
    cmd_find_match_winlink(state, |window_name| cmd_find_pattern_matches(name, window_name)) == NameMatch::Unique
}

/// Finds the pane `name` names: by id, in the current window, or (unless
/// `only`) as a window meaning its active pane.
unsafe fn cmd_find_get_pane(
    core: &CoreState,
    state: &mut FindState,
    current: &FindState,
    name: &[u8],
    only: bool,
) -> bool {
    crate::log_debug!("cmd_find_get_pane: {}", LogBytes(name));
    if name.starts_with(b"%") {
        let c_name = build_c_string_or_fatal(|output| output.bytes(name));
        let pane = window_pane_find_by_id_str(core, c_name.as_ptr());
        state.set_pane(pane.as_ref());
        if pane.is_null() {
            return false;
        }
        let pane = &*pane;
        state.set_window(
            pane.window()
                .as_ref(),
        );
        return cmd_find_best_session_with_window(state);
    }
    // Not an ID: only the place to look comes from the current state; the
    // pane is what this lookup finds.
    cmd_find_copy_state(state, current);
    state.set_pane(None);
    if cmd_find_get_pane_with_window(core, state, name) {
        return true;
    }
    if !only && cmd_find_get_window(core, state, current, name, false) {
        let window = &*state.window();
        state.set_pane(
            window
                .active()
                .as_ref(),
        );
        return true;
    }
    false
}

/// Finds the pane `name` names in the current window of the state's session,
/// or by id in any of its windows.
unsafe fn cmd_find_get_pane_with_session(core: &CoreState, state: &mut FindState, name: &[u8]) -> bool {
    crate::log_debug!("cmd_find_get_pane_with_session: {}", LogBytes(name),);
    if name.starts_with(b"%") {
        let c_name = build_c_string_or_fatal(|output| output.bytes(name));
        let pane = window_pane_find_by_id_str(core, c_name.as_ptr());
        state.set_pane(pane.as_ref());
        if pane.is_null() {
            return false;
        }
        let pane = &*pane;
        let window = &*pane.window();
        state.set_window(Some(window));
        return cmd_find_best_winlink_with_window(state);
    }
    let session = &*state.session();
    let winlink_pointer = session.current();
    let winlink = winlink_pointer.as_ref();
    state.set_winlink(winlink);
    cmd_find_use_winlink(state);
    cmd_find_get_pane_with_window(core, state, name)
}

/// Finds the pane `name` names in the state's window: by id, special (`!`,
/// `{up-of}`, ...), relative (`+n`, `-n`), index, then as a pane name.
unsafe fn cmd_find_get_pane_with_window(core: &CoreState, state: &mut FindState, name: &[u8]) -> bool {
    crate::log_debug!("cmd_find_get_pane_with_window: {}", LogBytes(name),);
    let text = name;
    let window_pointer = state.window();
    let window = &*window_pointer;

    if text.starts_with(b"%") {
        let c_name = build_c_string_or_fatal(|output| output.bytes(name));
        let pane = window_pane_find_by_id_str(core, c_name.as_ptr());
        state.set_pane(pane.as_ref());
        if pane.is_null() {
            return false;
        }
        let pane = &*pane;
        return pane.window() == window_pointer;
    }

    let special = match text {
        b"!" => Some(window_pane_last_first(window_pointer)),
        b"{up-of}" => Some(window_pane_find_up(window.active())),
        b"{down-of}" => Some(window_pane_find_down(window.active())),
        b"{left-of}" => Some(window_pane_find_left(window.active())),
        b"{right-of}" => Some(window_pane_find_right(window.active())),
        _ => None,
    };
    if let Some(pane) = special {
        state.set_pane(pane.as_ref());
        return !pane.is_null();
    }

    if let Some((&sign, digits)) = text.split_first()
        && (sign == b'+' || sign == b'-')
    {
        let Some(count) = relative_count(digits) else {
            return false;
        };
        // From 1 to `INT_MAX`, so it fits the unsigned count as it is.
        let count = count as u32;
        let active = window.active();
        let pane = if sign == b'+' {
            window_pane_next_by_number(window_pointer, active, count)
        } else {
            window_pane_previous_by_number(window_pointer, active, count)
        };
        state.set_pane(pane.as_ref());
        if !pane.is_null() {
            return true;
        }
    }

    if let Some(index) = target_index(text) {
        // From 0 to `INT_MAX`, so it fits the unsigned index as it is.
        let pane = window_pane_at_index(window_pointer, index as u32);
        state.set_pane(pane.as_ref());
        if !pane.is_null() {
            return true;
        }
    }

    let c_name = build_c_string_or_fatal(|output| output.bytes(name));
    let pane = window_find_string(window_pointer, c_name.as_ptr());
    state.set_pane(pane.as_ref());
    !pane.is_null()
}

pub fn cmd_find_clear_state(state: &mut FindState, flags: FindFlags) {
    *state = FindState {
        flags,
        index: -1,
        ..FindState::default()
    };
}
pub fn cmd_find_empty_state(state: &FindState) -> i32 {
    (state
        .session
        .is_none()
        && state
            .winlink
            .is_none()
        && state
            .window
            .is_none()
        && state
            .pane
            .is_none()) as i32
}
pub unsafe fn cmd_find_valid_state(state: &FindState) -> i32 {
    let session_pointer = state.session();
    let winlink_pointer = state.winlink();
    let window_pointer = state.window();
    let pane_pointer = state.pane();
    if session_pointer.is_null()
        || winlink_pointer.is_null()
        || window_pointer.is_null()
        || pane_pointer.is_null()
    {
        return 0;
    }
    if session_alive(session_pointer) == 0 {
        return 0;
    }
    let mut candidate = winlinks_first(&raw mut (*session_pointer).windows);
    while !candidate.is_null() {
        let candidate_winlink = &*candidate;
        if candidate_winlink.window() == window_pointer && candidate == winlink_pointer {
            break;
        }
        candidate = winlinks_next(candidate);
    }
    if candidate.is_null() {
        return 0;
    }
    let winlink = &*winlink_pointer;
    if window_pointer != winlink.window() {
        return 0;
    }
    window_has_pane(window_pointer, pane_pointer)
}
/// Copies what `source` found into `destination`, keeping the destination's
/// own flags.
pub fn cmd_find_copy_state(destination: &mut FindState, source: &FindState) {
    let flags = destination.flags;
    *destination = *source;
    destination.flags = flags;
}
/// Logs what `state` points at, one line per part, under `prefix`.
unsafe fn cmd_find_log_state(prefix: &str, state: &FindState) {
    let session_pointer = state.session();
    if session_pointer.is_null() {
        crate::log_debug!("{prefix}: s=none");
    } else {
        let session = &*session_pointer;
        let session_id = session.id;
        let session_id = session_id.get();
        crate::log_debug!(
            "{prefix}: s=${session_id} {}",
            LogBytes::new(
                session
                    .name
                    .as_slice()
            )
        );
    }
    let winlink_pointer = state.winlink();
    let window_pointer = state.window();
    if winlink_pointer.is_null() {
        crate::log_debug!("{prefix}: wl=none");
    } else {
        let winlink = &*winlink_pointer;
        let window = &*window_pointer;
        let window_id = window.id;
        let window_id = window_id.get();
        // C printed the index with `%u`, so a negative one shows its
        // unsigned bits.
        crate::log_debug!(
            "{prefix}: wl={} {} w=@{} {}",
            winlink.idx as u32,
            (winlink.window() == window_pointer) as i32,
            window_id,
            LogBytes::new(&window.name),
        );
    }
    let pane_pointer = state.pane();
    if pane_pointer.is_null() {
        crate::log_debug!("{prefix}: wp=none");
    } else {
        let pane = &*pane_pointer;
        let pane_id = pane.id;
        let pane_id = pane_id.get();
        crate::log_debug!("{prefix}: wp=%{pane_id}");
    }
    if state.index == -1 {
        crate::log_debug!("{prefix}: idx=none");
    } else {
        crate::log_debug!("{prefix}: idx={}", state.index);
    }
}
pub unsafe fn cmd_find_from_session(state: &mut FindState, session_pointer: *mut Session, flags: FindFlags) {
    cmd_find_clear_state(state, flags);
    let session = &*session_pointer;
    let winlink = &*session.current();
    let window = &*winlink.window();
    state.set_session(Some(session));
    state.set_winlink(Some(winlink));
    state.set_window(Some(window));
    let pane_pointer = window.active();
    let pane = pane_pointer.as_ref();
    state.set_pane(pane);
    cmd_find_log_state("cmd_find_from_session", state);
}
pub unsafe fn cmd_find_from_winlink(state: &mut FindState, winlink_pointer: *mut WinLink, flags: FindFlags) {
    cmd_find_clear_state(state, flags);
    let winlink = &*winlink_pointer;
    let window = &*winlink.window();
    let session_pointer = winlink.session();
    let session = session_pointer.as_ref();
    state.set_session(session);
    state.set_winlink(Some(winlink));
    state.set_window(Some(window));
    let pane_pointer = window.active();
    let pane = pane_pointer.as_ref();
    state.set_pane(pane);
    cmd_find_log_state("cmd_find_from_winlink", state);
}
pub unsafe fn cmd_find_from_session_window(
    state: &mut FindState,
    session: *mut Session,
    window: *mut Window,
    flags: FindFlags,
) -> i32 {
    cmd_find_clear_state(state, flags);
    state.set_session(session.as_ref());
    let window = &*window;
    state.set_window(Some(window));
    if !cmd_find_best_winlink_with_window(state) {
        cmd_find_clear_state(state, flags);
        return -1;
    }
    let pane_pointer = window.active();
    let pane = pane_pointer.as_ref();
    state.set_pane(pane);
    cmd_find_log_state("cmd_find_from_session_window", state);
    0
}
pub unsafe fn cmd_find_from_window(state: &mut FindState, window: *mut Window, flags: FindFlags) -> i32 {
    cmd_find_clear_state(state, flags);
    let window = &*window;
    state.set_window(Some(window));
    if !cmd_find_best_session_with_window(state) {
        cmd_find_clear_state(state, flags);
        return -1;
    }
    if !cmd_find_best_winlink_with_window(state) {
        cmd_find_clear_state(state, flags);
        return -1;
    }
    let pane_pointer = window.active();
    let pane = pane_pointer.as_ref();
    state.set_pane(pane);
    cmd_find_log_state("cmd_find_from_window", state);
    0
}
pub unsafe fn cmd_find_from_winlink_pane(
    state: &mut FindState,
    winlink_pointer: *mut WinLink,
    pane_pointer: *mut Pane,
    flags: FindFlags,
) {
    cmd_find_clear_state(state, flags);
    let winlink = &*winlink_pointer;
    let pane = &*pane_pointer;
    let session_pointer = winlink.session();
    let session = session_pointer.as_ref();
    let window_pointer = winlink.window();
    let window = window_pointer.as_ref();
    state.set_session(session);
    state.set_winlink(Some(winlink));
    state.index = winlink.idx;
    state.set_window(window);
    state.set_pane(Some(pane));
    cmd_find_log_state("cmd_find_from_winlink_pane", state);
}
pub unsafe fn cmd_find_from_pane(state: &mut FindState, pane_pointer: *mut Pane, flags: FindFlags) -> i32 {
    let pane = &*pane_pointer;
    if cmd_find_from_window(state, pane.window(), flags) != 0 {
        return -1;
    }
    state.set_pane(Some(pane));
    cmd_find_log_state("cmd_find_from_pane", state);
    0
}
pub unsafe fn cmd_find_from_nothing(state: &mut FindState, flags: FindFlags) -> i32 {
    cmd_find_clear_state(state, flags);
    let session = cmd_find_best_session(None, flags);
    if session.is_null() {
        cmd_find_clear_state(state, flags);
        return -1;
    }
    let session = &*session;
    let winlink = &*session.current();
    let window = &*winlink.window();
    state.set_session(Some(session));
    state.set_winlink(Some(winlink));
    state.index = winlink.idx;
    state.set_window(Some(window));
    let pane_pointer = window.active();
    let pane = pane_pointer.as_ref();
    state.set_pane(pane);
    cmd_find_log_state("cmd_find_from_nothing", state);
    0
}
pub unsafe fn cmd_find_from_mouse(state: &mut FindState, mouse: *mut MouseEvent, flags: FindFlags) -> i32 {
    cmd_find_clear_state(state, flags);
    if !(*mouse).valid {
        return -1;
    }
    let mut session = ptr::null_mut();
    let mut winlink = ptr::null_mut();
    let pane = cmd_mouse_pane(mouse, &raw mut session, &raw mut winlink);
    if pane.is_null() {
        cmd_find_clear_state(state, flags);
        return -1;
    }
    state.set_session(session.as_ref());
    state.set_winlink(winlink.as_ref());
    state.set_pane(pane.as_ref());
    let winlink = &*winlink;
    let window_pointer = winlink.window();
    let window = window_pointer.as_ref();
    state.set_window(window);
    cmd_find_log_state("cmd_find_from_mouse", state);
    0
}
pub unsafe fn cmd_find_from_client(state: &mut FindState, client: *mut Client, flags: FindFlags) -> i32 {
    if client.is_null() {
        return cmd_find_from_nothing(state, flags);
    }
    let client = &*client;
    let session_pointer = client.session();
    if !session_pointer.is_null() {
        cmd_find_clear_state(state, flags);
        let session = &*session_pointer;
        let winlink = &*session.current();
        let window = &*winlink.window();
        let pane = window.active();
        state.set_pane(pane.as_ref());
        if pane.is_null() {
            cmd_find_from_session(state, session_pointer, flags);
            return 0;
        }
        state.set_session(Some(session));
        state.set_winlink(Some(winlink));
        state.set_window(Some(window));
        cmd_find_log_state("cmd_find_from_client", state);
        return 0;
    }
    cmd_find_clear_state(state, flags);
    let inside = cmd_find_inside_pane(Some(client));
    if !inside.is_null() {
        let inside = &*inside;
        let window = inside
            .window()
            .as_ref();
        state.set_window(window);
        if cmd_find_best_session_with_window(state) {
            let session = &*state.session();
            let winlink = &*session.current();
            let window = &*winlink.window();
            state.set_winlink(Some(winlink));
            state.set_window(Some(window));
            let pane_pointer = window.active();
            let pane = pane_pointer.as_ref();
            state.set_pane(pane);
            cmd_find_log_state("cmd_find_from_client", state);
            return 0;
        }
    }
    cmd_find_from_nothing(state, flags)
}

/// Resolves `target` (the current state when null or empty) into `state` as
/// a `kind`: 0 when found, -1 after reporting why not.
/// [`FindFlags::CAN_FAIL`] returns 0 either way.
pub unsafe fn find_target(
    core: &CoreState,
    item: QueueItemId,
    current: FindState,
    target: *const c_char,
    kind: TargetKind,
    mut flags: FindFlags,
) -> Result<FindState, CmdError> {
    if flags.contains(FindFlags::CAN_FAIL) {
        flags |= FindFlags::QUIET;
    }
    let target = (!target.is_null()).then(|| borrowed_c_str!(target));
    crate::log_debug!(
        "cmd_find_target: target {}, type {}, item {}, flags {}",
        LogBytes(target.map_or(b"none", CStr::to_bytes)),
        match kind {
            TargetKind::Pane => "pane",
            TargetKind::Window => "window",
            TargetKind::Session => "session",
        },
        format_args!("{item:?}"),
        find_flag_names(flags),
    );
    let mut state = FindState::default();
    cmd_find_clear_state(&mut state, flags);

    let resolved = match cmd_find_pick_current(core, item, current, flags) {
        Some(current) => {
            if cmd_find_valid_state(&current) == 0 {
                crate::fatalx!("invalid current find state");
            }
            cmd_find_resolve(core, &mut state, item, &current, target.unwrap_or_default(), kind)
        }
        None => Err(TargetNotFound),
    };

    match resolved {
        Ok(()) => {
            cmd_find_log_state("cmd_find_target", &state);
            Ok(state)
        }
        Err(TargetNotFound) => {
            crate::log_debug!("cmd_find_target: error");
            if flags.contains(FindFlags::CAN_FAIL) {
                Ok(state)
            } else {
                Err(CmdError)
            }
        }
    }
}

/// `flags` as `cmd_find_target` logs them: comma-separated names, or `NONE`.
fn find_flag_names(flags: FindFlags) -> String {
    let names: Vec<&str> = FIND_FLAG_NAMES
        .iter()
        .filter(|(flag, _)| flags.contains(*flag))
        .map(|(_, name)| *name)
        .collect();
    if names.is_empty() {
        String::from("NONE")
    } else {
        names.join(",")
    }
}

/// The state a target is resolved against: the marked pane when asked for,
/// the queue's current target, or the client's; `from_client` holds the
/// last. Reports when there is none.
unsafe fn cmd_find_pick_current(
    core: &CoreState,
    item: QueueItemId,
    current: FindState,
    flags: FindFlags,
) -> Option<FindState> {
    if server_check_marked() != 0 && flags.contains(FindFlags::DEFAULT_MARKED) {
        crate::log_debug!("cmd_find_target: current is marked pane");
        return Some(marked_pane_state());
    }
    if cmd_find_valid_state(&current) != 0 {
        crate::log_debug!("cmd_find_target: current is from queue");
        return Some(current);
    }
    let mut from_client = FindState::default();
    if cmd_find_from_client(
        &mut from_client,
        core.queue_item(item)
            .client(),
        flags,
    ) == 0
    {
        crate::log_debug!("cmd_find_target: current is from client");
        return Some(from_client);
    }
    cmd_find_report(core, item, flags, |message| message.bytes(b"no current target"));
    None
}

/// Reports a failed lookup, unless `flags` ask for quiet.
unsafe fn cmd_find_report(
    core: &CoreState,
    item: QueueItemId,
    flags: FindFlags,
    build: impl FnOnce(&mut ByteWriter),
) -> TargetNotFound {
    if !flags.contains(FindFlags::QUIET) {
        core.queue_item(item)
            .error_fmt(build);
    }
    TargetNotFound
}

/// Resolves `target` into `state`, relative to `current`: the current
/// state itself, the client's (`@`), the mouse's (`=`), the marked pane
/// (`~`), or the parts the target names.
unsafe fn cmd_find_resolve(
    core: &CoreState,
    state: &mut FindState,
    item: QueueItemId,
    current: &FindState,
    target: &CStr,
    kind: TargetKind,
) -> Result<(), TargetNotFound> {
    match target.to_bytes() {
        b"" => {
            cmd_find_use_current(state, current);
            Ok(())
        }
        b"@" | b"{active}" | b"{current}" => {
            let client_pointer = core
                .queue_item(item)
                .client();
            let session_pointer = if client_pointer.is_null() {
                ptr::null_mut()
            } else {
                let client = &*client_pointer;
                client.session()
            };
            let Some(session) = session_pointer.as_ref() else {
                // Reported even when quiet.
                core.queue_item(item)
                    .error_fmt(|message| message.bytes(b"no current client"));
                return Err(TargetNotFound);
            };
            let winlink = &*session.current();
            let window = &*winlink.window();
            state.set_winlink(Some(winlink));
            let pane_pointer = window.active();
            let pane = pane_pointer.as_ref();
            state.set_pane(pane);
            state.set_window(Some(window));
            Ok(())
        }
        b"=" | b"{mouse}" => cmd_find_from_mouse_target(core, state, item, kind),
        b"~" | b"{marked}" => {
            if server_check_marked() == 0 {
                return Err(cmd_find_report(core, item, state.flags, |message| {
                    message.bytes(b"no marked target")
                }));
            }
            let marked = marked_pane_state();
            cmd_find_copy_state(state, &marked);
            Ok(())
        }
        _ => cmd_find_resolve_parts(core, state, item, current, target, kind),
    }
}

/// Copies the current state; a window index target leaves the index unset.
fn cmd_find_use_current(state: &mut FindState, current: &FindState) {
    cmd_find_copy_state(state, current);
    let flags = state.flags;
    if flags.contains(FindFlags::WINDOW_INDEX) {
        state.index = -1;
    }
}

/// Resolves the mouse target: the pane under the mouse for a pane target,
/// otherwise its window (or its session's current one) and active pane.
unsafe fn cmd_find_from_mouse_target(
    core: &CoreState,
    state: &mut FindState,
    item: QueueItemId,
    kind: TargetKind,
) -> Result<(), TargetNotFound> {
    let mouse = &raw mut (*core
        .queue_item(item)
        .event())
    .m;
    let mut session = state.session();
    if kind == TargetKind::Pane {
        let mut winlink = state.winlink();
        let pane = cmd_mouse_pane(mouse, &raw mut session, &raw mut winlink);
        state.set_session(session.as_ref());
        state.set_winlink(winlink.as_ref());
        state.set_pane(pane.as_ref());
        if !pane.is_null() {
            let winlink = &*winlink;
            let window_pointer = winlink.window();
            let window = window_pointer.as_ref();
            state.set_window(window);
            return Ok(());
        }
    }
    let mut winlink = cmd_mouse_window(mouse, &raw mut session);
    state.set_session(session.as_ref());
    if winlink.is_null() && !session.is_null() {
        let session = &*session;
        winlink = session.current();
    }
    state.set_winlink(winlink.as_ref());
    if !winlink.is_null() {
        let winlink = &*winlink;
        let window = &*winlink.window();
        state.set_window(Some(window));
        let pane_pointer = window.active();
        let pane = pane_pointer.as_ref();
        state.set_pane(pane);
    }
    let pane_pointer = state.pane();
    if pane_pointer.is_null() {
        return Err(cmd_find_report(core, item, state.flags, |message| message.bytes(b"no mouse target")));
    }
    Ok(())
}

/// Where looking up the parts of a target ended.
enum PartsLookup<'a> {
    Found,
    /// The target named no part, so it means the current state.
    Current,
    MissingWindow(&'a [u8]),
    MissingPane(&'a [u8]),
}

/// Resolves a `session:window.pane` target (see [`TargetSpec::parse`]).
unsafe fn cmd_find_resolve_parts(
    core: &CoreState,
    state: &mut FindState,
    item: QueueItemId,
    current: &FindState,
    target: &CStr,
    kind: TargetKind,
) -> Result<(), TargetNotFound> {
    // Step 1: split the target.
    let spec = TargetSpec::parse(target.to_bytes(), kind);
    if spec.exact_session {
        state.flags |= FindFlags::EXACT_SESSION;
    }
    if spec.exact_window {
        state.flags |= FindFlags::EXACT_WINDOW;
    }
    let flags = state.flags;
    let session = spec
        .session
        .as_deref();
    let window = spec
        .window
        .as_deref();
    let pane = spec
        .pane
        .as_deref();
    // Parts are never empty, so this is empty only when none is named. C
    // logged them with no separator between.
    let mut named = Vec::new();
    for (label, name) in [(&b"session "[..], session), (b"window ", window), (b"pane ", pane)] {
        if let Some(name) = name {
            named.extend_from_slice(label);
            named.extend_from_slice(name);
        }
    }
    if !named.is_empty() {
        crate::log_debug!("cmd_find_target: target {} is {}", LogBytes(target.to_bytes()), LogBytes(&named),);
    }
    if pane.is_some() && flags.contains(FindFlags::WINDOW_INDEX) {
        return Err(cmd_find_report(core, item, flags, |message| message.bytes(b"can't specify pane here")));
    }

    // Step 2: a session first, then a window and pane inside it; without a
    // session, a window or pane may fall back as the spec allows.
    if let Some(session) = session
        && !cmd_find_get_session(core, state, session)
    {
        return Err(cmd_find_report(core, item, flags, |message| {
            message.bytes(b"can't find session: ");
            message.bytes(session);
        }));
    }
    let lookup = match (session, window, pane) {
        (Some(_), None, None) => {
            let session = &*state.session();
            let winlink = &*session.current();
            let window = &*winlink.window();
            state.set_winlink(Some(winlink));
            state.index = -1;
            state.set_window(Some(window));
            let pane_pointer = window.active();
            let pane = pane_pointer.as_ref();
            state.set_pane(pane);
            PartsLookup::Found
        }
        (Some(_), Some(window), None) => {
            if cmd_find_get_window_with_session(core, state, window) {
                cmd_find_use_active_pane(state);
                PartsLookup::Found
            } else {
                PartsLookup::MissingWindow(window)
            }
        }
        (Some(_), None, Some(pane)) => {
            if cmd_find_get_pane_with_session(core, state, pane) {
                PartsLookup::Found
            } else {
                PartsLookup::MissingPane(pane)
            }
        }
        (Some(_), Some(window), Some(pane)) => {
            if !cmd_find_get_window_with_session(core, state, window) {
                PartsLookup::MissingWindow(window)
            } else if cmd_find_get_pane_with_window(core, state, pane) {
                PartsLookup::Found
            } else {
                PartsLookup::MissingPane(pane)
            }
        }
        (None, Some(window), Some(pane)) => {
            if !cmd_find_get_window(core, state, current, window, spec.window_only) {
                PartsLookup::MissingWindow(window)
            } else if cmd_find_get_pane_with_window(core, state, pane) {
                PartsLookup::Found
            } else {
                PartsLookup::MissingPane(pane)
            }
        }
        (None, Some(window), None) => {
            if cmd_find_get_window(core, state, current, window, spec.window_only) {
                cmd_find_use_active_pane(state);
                PartsLookup::Found
            } else {
                PartsLookup::MissingWindow(window)
            }
        }
        (None, None, Some(pane)) => {
            if cmd_find_get_pane(core, state, current, pane, spec.pane_only) {
                PartsLookup::Found
            } else {
                PartsLookup::MissingPane(pane)
            }
        }
        (None, None, None) => PartsLookup::Current,
    };

    match lookup {
        PartsLookup::Found => Ok(()),
        PartsLookup::Current => {
            cmd_find_use_current(state, current);
            Ok(())
        }
        PartsLookup::MissingWindow(name) => Err(cmd_find_report(core, item, flags, |message| {
            message.bytes(b"can't find window: ");
            message.bytes(name);
        })),
        PartsLookup::MissingPane(name) => Err(cmd_find_report(core, item, flags, |message| {
            message.bytes(b"can't find pane: ");
            message.bytes(name);
        })),
    }
}

/// Takes the active pane of the window the state's winlink shows, when there
/// is one; a window index that does not exist yet has none.
unsafe fn cmd_find_use_active_pane(state: &mut FindState) {
    let winlink_pointer = state.winlink();
    if let Some(winlink) = winlink_pointer.as_ref() {
        let window = &*winlink.window();
        let pane_pointer = window.active();
        let pane = pane_pointer.as_ref();
        state.set_pane(pane);
    }
}

/// The client to use when none is named: the item's own when it is attached,
/// else the best client for the session holding the pane it runs in, or for
/// the best session.
unsafe fn cmd_find_current_client(item: Option<(&CoreState, QueueItemId)>, quiet: bool) -> *mut Client {
    let client_pointer = item.map_or(ptr::null_mut(), |(core, item)| {
        core.queue_item(item)
            .client()
    });
    if let Some(client) = client_pointer.as_ref()
        && !client
            .session()
            .is_null()
    {
        return client_pointer;
    }
    let mut found = ptr::null_mut();
    let inside = cmd_find_inside_pane(client_pointer.as_ref());
    if !inside.is_null() {
        let mut state = FindState::default();
        cmd_find_clear_state(&mut state, FindFlags::QUIET);
        let inside = &*inside;
        let window_pointer = inside.window();
        let window = window_pointer.as_ref();
        state.set_window(window);
        if cmd_find_best_session_with_window(&mut state) {
            found = cmd_find_best_client(state.session());
        }
    } else {
        let session_pointer = cmd_find_best_session(None, FindFlags::QUIET);
        if !session_pointer.is_null() {
            found = cmd_find_best_client(session_pointer);
        }
    }
    if found.is_null()
        && let Some((core, item)) = item
        && !quiet
    {
        core.queue_item(item)
            .error_fmt(|message| message.bytes(b"no current client"));
    }
    crate::log_debug!("cmd_find_current_client: no target, return {}", CPointer(found),);
    found
}
/// The attached client `target` names (see [`client_target_matches`]), or
/// the current one when `target` is null. Unless `quiet`, a miss is reported.
pub unsafe fn cmd_find_client(
    item: Option<(&CoreState, QueueItemId)>,
    target: *const ::core::ffi::c_char,
    quiet: bool,
) -> *mut Client {
    if target.is_null() {
        return cmd_find_current_client(item, quiet);
    }
    let name = client_target_name(borrowed_c_str!(target).to_bytes());
    let found = server_clients!(snapshot)
        .into_iter()
        .find(|&client| {
            !(*client)
                .session()
                .is_null()
                && client_target_matches(name, (*client).name(), (*client).tty_name())
        })
        .unwrap_or(ptr::null_mut());
    if found.is_null()
        && let Some((core, item)) = item
        && !quiet
    {
        core.queue_item(item)
            .error_fmt(|message| {
                message.bytes(b"can't find client: ");
                message.bytes(name);
            });
    }
    crate::log_debug!("cmd_find_client: target {}, return {}", LogBytes::new(name), CPointer(found),);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pieces a person writes into a target, including every alias.
    const TARGET_PIECES: [&[u8]; 8] = [b"", b"s", b"=", b"{start}", b"{up-of}", b"1", b"\xff", b"$"];

    fn spec(session: Option<&[u8]>, window: Option<&[u8]>, pane: Option<&[u8]>) -> TargetSpec {
        let part = |name: Option<&[u8]>| name.map(BString::from);
        TargetSpec {
            session: part(session),
            window: part(window),
            pane: part(pane),
            ..TargetSpec::default()
        }
    }

    fn parsed(target: &[u8], kind: TargetKind) -> TargetSpec {
        TargetSpec::parse(target, kind)
    }

    /// Cases from the differential run against the C split (182,706
    /// targets over a corpus of aliases, sigils, exact
    /// names, out-of-range numbers and non-UTF-8 bytes, plus every string of
    /// up to 4 bytes over `:.=$@%+-!{a1\xff`, each as all three kinds).
    #[test]
    fn targets_split_into_session_window_and_pane() {
        assert_eq!(parsed(b"", TargetKind::Pane), TargetSpec::default());
        assert_eq!(parsed(b"name", TargetKind::Session), spec(Some(b"name"), None, None));
        assert_eq!(parsed(b"name", TargetKind::Window), spec(None, Some(b"name"), None));
        assert_eq!(parsed(b"name", TargetKind::Pane), spec(None, None, Some(b"name")));
        // A sigil overrides the kind.
        assert_eq!(parsed(b"$1", TargetKind::Pane), spec(Some(b"$1"), None, None));
        assert_eq!(parsed(b"@2", TargetKind::Session), spec(None, Some(b"@2"), None));
        assert_eq!(parsed(b"%3", TargetKind::Window), spec(None, None, Some(b"%3")));

        assert_eq!(
            parsed(b"s:w.p", TargetKind::Session),
            TargetSpec {
                window_only: true,
                pane_only: true,
                ..spec(Some(b"s"), Some(b"w"), Some(b"p"))
            }
        );
        assert_eq!(
            parsed(b"s:", TargetKind::Pane),
            TargetSpec {
                window_only: true,
                ..spec(Some(b"s"), None, None)
            },
        );
        assert_eq!(
            parsed(b"w.p", TargetKind::Session),
            TargetSpec {
                pane_only: true,
                ..spec(None, Some(b"w"), Some(b"p"))
            },
        );
        // The `.` is only looked for after the `:`, and only the first of
        // each splits.
        assert_eq!(
            parsed(b"s.w:p", TargetKind::Pane),
            TargetSpec {
                window_only: true,
                ..spec(Some(b"s.w"), Some(b"p"), None)
            },
        );
        assert_eq!(
            parsed(b"a:b.c.d", TargetKind::Pane),
            TargetSpec {
                window_only: true,
                pane_only: true,
                ..spec(Some(b"a"), Some(b"b"), Some(b"c.d"))
            },
        );
    }

    #[test]
    fn exact_names_and_aliases_apply_per_part() {
        assert_eq!(
            parsed(b"=s:=w.=p", TargetKind::Pane),
            TargetSpec {
                window_only: true,
                pane_only: true,
                exact_session: true,
                exact_window: true,
                ..spec(Some(b"s"), Some(b"w"), Some(b"=p"))
            },
        );
        // An `=` alone still asks for exactness but names nothing.
        assert_eq!(
            parsed(b"=:=.", TargetKind::Pane),
            TargetSpec {
                window_only: true,
                pane_only: true,
                exact_session: true,
                exact_window: true,
                ..TargetSpec::default()
            },
        );
        // Aliases apply after the `=`, and sessions have none.
        assert_eq!(
            parsed(b"={start}", TargetKind::Window),
            TargetSpec {
                exact_window: true,
                ..spec(None, Some(b"^"), None)
            },
        );
        assert_eq!(
            parsed(b"{marked}:{last}.{up-of}", TargetKind::Pane),
            TargetSpec {
                window_only: true,
                pane_only: true,
                ..spec(Some(b"{marked}"), Some(b"!"), Some(b"{up-of}"))
            },
        );
        assert_eq!(parsed(b"{top-left}", TargetKind::Pane), spec(None, None, Some(b"top-left")));
        assert_eq!(parsed(b"{top-left}", TargetKind::Window), spec(None, Some(b"{top-left}"), None));
        // Bytes pass through untouched, numbers unparsed.
        assert_eq!(
            parsed(b"\xff:\x80.+2147483648", TargetKind::Pane),
            TargetSpec {
                window_only: true,
                pane_only: true,
                ..spec(Some(b"\xff"), Some(b"\x80"), Some(b"+2147483648"))
            },
        );
    }

    #[test]
    fn every_short_target_parses() {
        // No combination of pieces panics or loses the split invariants.
        for first in TARGET_PIECES {
            for second in TARGET_PIECES {
                for separator in [&b""[..], b":", b".", b":."] {
                    let target = [first, separator, second].concat();
                    for kind in [TargetKind::Session, TargetKind::Window, TargetKind::Pane] {
                        let spec = parsed(&target, kind);
                        assert_eq!(spec.window_only, target.contains(&b':'));
                        for part in [&spec.session, &spec.window, &spec.pane]
                            .into_iter()
                            .flatten()
                        {
                            assert!(
                                !part
                                    .as_slice()
                                    .is_empty()
                            );
                        }
                    }
                }
            }
        }
    }

    /// Cases from the differential run against the C comparisons (18,600
    /// client targets and 1,600 name pairs).
    #[test]
    fn client_targets_match_name_tty_or_tty_under_dev() {
        let matches = |target: &[u8], name: &[u8], ttyname: &[u8]| {
            client_target_matches(client_target_name(target), name, ttyname)
        };
        assert!(matches(b"client-42", b"client-42", b""));
        assert!(matches(b"/dev/pts/1", b"client-42", b"/dev/pts/1"));
        assert!(matches(b"pts/1", b"client-42", b"/dev/pts/1"));
        // One trailing `:` is dropped, not two.
        assert!(matches(b"pts/1:", b"client-42", b"/dev/pts/1"));
        assert!(!matches(b"pts/1::", b"client-42", b"/dev/pts/1"));
        // An empty tty matches nothing, not even an empty target.
        assert!(!matches(b"", b"client-42", b""));
        assert!(matches(b"", b"client-42", b"/dev/"));
        assert!(!matches(b"pts/1", b"client-42", b"pts/2"));
        assert!(!matches(b"\xff", b"client-42", b"/dev/\xfe"));
        assert!(matches(b"\xff", b"client-42", b"/dev/\xff"));
    }

    #[test]
    fn relative_counts_and_indexes_stay_within_int() {
        assert_eq!(relative_count(b""), Some(1));
        assert_eq!(relative_count(b"3"), Some(3));
        assert_eq!(relative_count(b"0"), None);
        assert_eq!(relative_count(b"2147483647"), Some(i32::MAX));
        assert_eq!(relative_count(b"2147483648"), None);
        assert_eq!(relative_count(b"99999999999999999999"), None);
        assert_eq!(relative_count(b"x"), None);
        assert_eq!(target_index(b"0"), Some(0));
        assert_eq!(target_index(b"2147483647"), Some(i32::MAX));
        assert_eq!(target_index(b"2147483648"), None);
        assert_eq!(target_index(b"-1"), None);
        assert_eq!(target_index(b"1x"), None);
    }

    /// Cases from the differential run against the C `strlcat` list (all 128
    /// flag sets).
    #[test]
    fn flag_names_list_the_set_flags_in_tmux_order() {
        assert_eq!(find_flag_names(FindFlags::empty()), "NONE");
        assert_eq!(find_flag_names(FindFlags::QUIET | FindFlags::CAN_FAIL), "QUIET,CANFAIL");
        assert_eq!(
            find_flag_names(FindFlags::all()),
            "PREFER_UNATTACHED,QUIET,WINDOW_INDEX,DEFAULT_MARKED,EXACT_SESSION,EXACT_WINDOW,CANFAIL",
        );
    }

    #[test]
    fn pointers_print_like_c() {
        assert_eq!(CPointer(ptr::null::<u8>()).to_string(), "(nil)");
        assert_eq!(CPointer(0x1234 as *const u8).to_string(), "0x1234");
    }
}
