use crate::app::core::CoreState;
use crate::app::log::LogBytes;
use crate::app::server::{marked_pane_state, server_check_marked};
use crate::command::cmd::CmdError;
use crate::command::command_queues::CommandQueues;
use crate::command::target_finder::TargetFinder;
use crate::mux::model::{ClientKey, ModelRegistry, PaneKey, SessionKey, WinLinkKey, WindowKey};
pub use crate::mux::session::Session;

use crate::config::options::OptionOwner;
use crate::mux::window::{Direction, window_find_string};
pub use crate::mux::window::{Pane, WinLink, Window};
use crate::platform::bytes::ByteWriter;
use crate::platform::compat::strtonum::strtonum;
use crate::platform::fnmatch;
use crate::terminal::tty_keys::MouseEvent;
use bstr::{BString, ByteSlice};
use std::fmt;
use std::ptr;

use crate::command::cmd_queue::QueueItemId;
use crate::platform::libc_bindings::INT_MAX;
/// A resolved target: the session, winlink, window and pane a lookup found.
///
/// The objects are held by registry key, not address. A state kept across
/// commands (the marked pane, a queued item, an event payload) then reads
/// `None` once its object is freed, rather than a dangling address or a new
/// object that happens to reuse it.
#[derive(Copy, Clone)]
pub struct FindState {
    pub flags: FindFlags,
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
        session: None,
        winlink: None,
        window: None,
        pane: None,
        index: 0,
    };

    /// Returns the stored session key without checking whether it still resolves.
    #[inline]
    pub(crate) fn session_key(&self) -> Option<SessionKey> {
        self.session
    }

    /// The session found, or `None` once it is freed.
    pub(crate) fn session_in<'r>(&self, registry: &'r ModelRegistry) -> Option<&'r Session> {
        registry.session(self.session?)
    }

    /// Records the session found.
    pub fn set_session(&mut self, session: Option<&Session>) {
        self.session = session.and_then(|session| session.key);
    }

    /// Returns the stored winlink key without checking whether it still resolves.
    #[inline]
    pub(crate) fn winlink_key(&self) -> Option<WinLinkKey> {
        self.winlink
    }

    /// The winlink found, or `None` once it is freed.
    pub(crate) fn winlink_in<'r>(&self, registry: &'r ModelRegistry) -> Option<&'r WinLink> {
        registry.winlink(self.winlink?)
    }

    /// Records the winlink found.
    pub fn set_winlink(&mut self, winlink: Option<&WinLink>) {
        self.winlink = winlink.and_then(|winlink| winlink.key);
    }

    /// Returns the stored window key without checking whether it still resolves.
    #[inline]
    pub(crate) fn window_key(&self) -> Option<WindowKey> {
        self.window
    }

    /// The window found, or `None` once its storage is freed. A destroyed
    /// window whose panes are not freed yet still resolves.
    pub(crate) fn window_in<'r>(&self, registry: &'r ModelRegistry) -> Option<&'r Window> {
        registry.window_storage(self.window?)
    }

    /// Records the window found.
    pub fn set_window(&mut self, window: Option<&Window>) {
        self.window = window.and_then(|window| window.key);
    }

    /// Returns the stored pane key without checking whether it still resolves.
    #[inline]
    pub(crate) fn pane_key(&self) -> Option<PaneKey> {
        self.pane
    }

    /// The pane found, or `None` once it is freed.
    pub(crate) fn pane_in<'r>(&self, registry: &'r ModelRegistry) -> Option<&'r Pane> {
        registry.pane(self.pane?)
    }

    /// Records the pane found.
    pub fn set_pane(&mut self, pane: Option<&Pane>) {
        self.pane = pane.and_then(|pane| pane.key);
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
pub(super) fn client_target_name(target: &[u8]) -> &[u8] {
    target
        .strip_suffix(b":")
        .unwrap_or(target)
}

/// Whether `target` names a client: by its name, its tty, or its tty
/// without the leading `/dev/`.
pub(super) fn client_target_matches(target: &[u8], name: &[u8], ttyname: &[u8]) -> bool {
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

/// The most recently active attached client, scoped to the session when it has clients.
pub(crate) fn cmd_find_best_client(core: &CoreState, session: SessionKey) -> Option<ClientKey> {
    core.with_registry(|registry| TargetFinder::new(registry).best_client(session))
}

/// Why a named target could not be selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FindError {
    Missing,
    Ambiguous,
}

impl fmt::Display for FindError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Missing => "target not found",
            Self::Ambiguous => "target is ambiguous",
        })
    }
}

impl std::error::Error for FindError {}

/// Points `state` at the best session holding its window, and at its winlink.
impl FindState {
    fn best_session_with_window(&mut self, registry: &ModelRegistry) -> bool {
        let window = self
            .window
            .expect("target has a window");
        let holding = TargetFinder::new(registry)
            .session_keys()
            .filter(|&key| {
                registry
                    .session_records()
                    .has_window(key, window)
            });
        self.session = TargetFinder::new(registry).best_session(holding, self.flags);
        self.session
            .is_some()
            && self.best_winlink_with_window(registry)
    }

    /// Points `state` at the winlink of its session showing its window,
    /// preferring the current one.
    fn best_winlink_with_window(&mut self, registry: &ModelRegistry) -> bool {
        let session = self
            .session
            .expect("target has a session");
        let window = self
            .window
            .expect("target has a window");
        let Some(key) = TargetFinder::new(registry).best_winlink(session, window) else {
            return false;
        };
        self.winlink = Some(key);
        self.index = registry
            .winlink(key)
            .expect("matched link is live")
            .idx;
        true
    }

    /// Takes the window and index from the state's winlink.
    fn use_winlink(&mut self, registry: &ModelRegistry) {
        let key = self
            .winlink
            .expect("resolved target has a winlink");
        let winlink = registry
            .winlink(key)
            .expect("resolved winlink is live");
        self.index = winlink.idx;
        self.window = winlink.window_key();
    }

    /// A session-only target keeps its caller's index sentinel.
    fn use_session_current(&mut self, registry: &ModelRegistry) {
        let session = registry
            .session(
                self.session
                    .expect("target has a session"),
            )
            .expect("target session is live");
        self.winlink = session.current_key();
        let index = self.index;
        self.use_winlink(registry);
        self.index = index;
        self.use_active_pane(registry);
    }

    /// Points `state` at the one winlink of its session whose window name
    /// `matches`. Several matches leave the winlink at the first and none leave
    /// it unset, as tmux did.
    fn match_winlink(&mut self, registry: &ModelRegistry, matches: impl Fn(&[u8]) -> bool) -> NameMatch {
        self.winlink = None;
        let session = registry
            .session(
                self.session
                    .expect("target has a session"),
            )
            .expect("target session is live");
        for key in session.winlink_keys() {
            let winlink = registry
                .winlink(key)
                .expect("session link is live");
            let window = registry
                .window(
                    winlink
                        .window_key()
                        .expect("link has a window"),
                )
                .expect("linked window is live");
            if matches(&window.name) {
                if self
                    .winlink
                    .is_some()
                {
                    return NameMatch::Ambiguous;
                }
                self.winlink = Some(key);
            }
        }
        if self
            .winlink
            .is_none()
        {
            return NameMatch::Unmatched;
        }
        self.use_winlink(registry);
        NameMatch::Unique
    }
}

/// Whether `pattern` matches `name` as an `fnmatch(3)` pattern.
fn cmd_find_pattern_matches(pattern: &[u8], name: &[u8]) -> bool {
    fnmatch::matches(pattern, name, false)
}

/// Finds the session `name` names: by id, full name, client, then the one
/// session it is a prefix of or matches as a pattern.
impl FindState {
    fn get_session(&mut self, core: &CoreState, name: &[u8]) -> bool {
        crate::log_debug!("cmd_find_get_session: {}", LogBytes(name));
        self.session = core.with_registry(|registry| {
            TargetFinder::new(registry)
                .session_target(name, self.flags)
                .ok()
        });
        self.session
            .is_some()
    }

    /// Finds the window `name` names: by id, in the current session, or (unless
    /// `only`) as a session meaning its current window.
    fn get_window(&mut self, core: &CoreState, current: &FindState, name: &[u8], only: bool) -> bool {
        crate::log_debug!("cmd_find_get_window: {}", LogBytes(name));
        if name.starts_with(b"@") {
            return core.with_registry(|registry| {
                self.window = TargetFinder::new(registry).window_id(name);
                self.window
                    .is_some()
                    && self.best_session_with_window(registry)
            });
        }
        // Not an ID, so look in the current session.
        self.session = current.session;
        if self.get_window_with_session(core, name) {
            return true;
        }
        if !only && self.get_session(core, name) {
            core.with_registry(|registry| {
                let session = registry
                    .session(
                        self.session
                            .expect("matched session"),
                    )
                    .expect("matched session is live");
                self.winlink = session.current_key();
                let index = self.index;
                self.use_winlink(registry);
                if self
                    .flags
                    .contains(FindFlags::WINDOW_INDEX)
                {
                    self.index = index;
                }
            });
            return true;
        }
        false
    }

    /// Finds the window `name` names in the state's session: by id, relative
    /// (`+n`, `-n`), special (`!`, `^`, `$`), index, then exact name, the one
    /// prefix and the one pattern match. `=` (exact) skips the relative, special
    /// and inexact forms.
    fn get_window_with_session(&mut self, core: &CoreState, name: &[u8]) -> bool {
        crate::log_debug!("cmd_find_get_window_with_session: {}", LogBytes(name),);
        core.with_registry(|registry| {
            let text = name;
            let flags = self.flags;
            let exact = flags.contains(FindFlags::EXACT_WINDOW);
            let session_key = self
                .session
                .expect("target has a session");
            let session = registry
                .session(session_key)
                .expect("target session is live");
            let current_winlink = session
                .current_key()
                .expect("target session has a current link");
            let current_winlink_ref = registry
                .winlink(current_winlink)
                .expect("current link is live");
            self.winlink = Some(current_winlink);
            self.window = current_winlink_ref.window_key();

            if text.starts_with(b"@") {
                self.window = TargetFinder::new(registry).window_id(name);
                let Some(window) = self.window else { return false };
                if !registry
                    .session_records()
                    .has_window(session_key, window)
                {
                    return false;
                }
                return self.best_winlink_with_window(registry);
            }

            if !exact
                && let Some((&sign, digits)) = text.split_first()
                && (sign == b'+' || sign == b'-')
            {
                let Some(count) = relative_count(digits) else {
                    return false;
                };
                let current = current_winlink_ref.idx;
                if self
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
                    self.index = index;
                    return true;
                }
                self.winlink = Some(
                    registry
                        .winlinks()
                        .advance_winlink(current_winlink, session_key, count, sign == b'+'),
                );
                self.use_winlink(registry);
                return true;
            }

            if !exact {
                let special = match text {
                    b"!" => Some(session.last_link_key()),
                    b"^" => Some(
                        session
                            .winlink_keys()
                            .next(),
                    ),
                    b"$" => Some(
                        session
                            .winlink_keys()
                            .next_back(),
                    ),
                    _ => None,
                };
                if let Some(winlink) = special {
                    self.winlink = winlink;
                    if winlink.is_none() {
                        return false;
                    }
                    self.use_winlink(registry);
                    return true;
                }
            }

            if !text.starts_with(b"+")
                && !text.starts_with(b"-")
                && let Some(index) = target_index(text)
            {
                self.winlink = session.winlink_at_index(index);
                if self
                    .winlink
                    .is_some()
                {
                    self.use_winlink(registry);
                    return true;
                }
                if self
                    .flags
                    .contains(FindFlags::WINDOW_INDEX)
                {
                    self.index = index;
                    return true;
                }
            }

            match self.match_winlink(registry, |window_name| window_name == name) {
                NameMatch::Unique => return true,
                NameMatch::Ambiguous => return false,
                NameMatch::Unmatched if exact => return false,
                NameMatch::Unmatched => {}
            }
            match self.match_winlink(registry, |window_name| window_name.starts_with(text)) {
                NameMatch::Unique => return true,
                NameMatch::Ambiguous => return false,
                NameMatch::Unmatched => {}
            }
            self.match_winlink(registry, |window_name| cmd_find_pattern_matches(name, window_name))
                == NameMatch::Unique
        })
    }

    /// Finds the pane `name` names: by id, in the current window, or (unless
    /// `only`) as a window meaning its active pane.
    fn get_pane(&mut self, core: &CoreState, current: &FindState, name: &[u8], only: bool) -> bool {
        crate::log_debug!("cmd_find_get_pane: {}", LogBytes(name));
        if name.starts_with(b"%") {
            return core.with_registry(|registry| {
                self.pane = TargetFinder::new(registry).pane_id(name);
                let Some(key) = self.pane else { return false };
                self.window = registry
                    .pane(key)
                    .expect("matched pane is live")
                    .window_key();
                self.best_session_with_window(registry)
            });
        }
        // Not an ID: only the place to look comes from the current state; the
        // pane is what this lookup finds.
        cmd_find_copy_state(self, current);
        self.set_pane(None);
        if self.get_pane_with_window(core, name) {
            return true;
        }
        if !only && self.get_window(core, current, name, false) {
            core.with_registry(|registry| self.use_active_pane(registry));
            return true;
        }
        false
    }

    /// Finds the pane `name` names in the current window of the state's session,
    /// or by id in any of its windows.
    fn get_pane_with_session(&mut self, core: &CoreState, name: &[u8]) -> bool {
        crate::log_debug!("cmd_find_get_pane_with_session: {}", LogBytes(name),);
        if name.starts_with(b"%") {
            return core.with_registry(|registry| {
                self.pane = TargetFinder::new(registry).pane_id(name);
                let Some(key) = self.pane else { return false };
                self.window = registry
                    .pane(key)
                    .expect("matched pane is live")
                    .window_key();
                self.best_winlink_with_window(registry)
            });
        }
        core.with_registry(|registry| {
            let session = registry
                .session(
                    self.session
                        .expect("target has a session"),
                )
                .expect("target session is live");
            self.winlink = session.current_key();
            self.use_winlink(registry);
        });
        self.get_pane_with_window(core, name)
    }

    /// Finds the pane `name` names in the state's window: by id, special (`!`,
    /// `{up-of}`, ...), relative (`+n`, `-n`), index, then as a pane name.
    fn get_pane_with_window(&mut self, core: &CoreState, name: &[u8]) -> bool {
        crate::log_debug!("cmd_find_get_pane_with_window: {}", LogBytes(name),);
        let text = name;

        if text.starts_with(b"%") {
            return core.with_registry(|registry| {
                self.pane = TargetFinder::new(registry).pane_id(name);
                let Some(key) = self.pane else { return false };
                registry
                    .pane(key)
                    .expect("matched pane is live")
                    .window_key()
                    == self.window
            });
        }

        match text {
            b"!" => {
                self.pane = core.with_registry(|registry| {
                    let window = registry
                        .window(
                            self.window
                                .expect("target has a window"),
                        )
                        .expect("target window is live");
                    window
                        .history_keys()
                        .next()
                });
                return self
                    .pane
                    .is_some();
            }
            b"{up-of}" | b"{down-of}" | b"{left-of}" | b"{right-of}" => {
                let direction = match text {
                    b"{up-of}" => Direction::Up,
                    b"{down-of}" => Direction::Down,
                    b"{left-of}" => Direction::Left,
                    _ => Direction::Right,
                };
                let key = self
                    .window
                    .expect("target has a window");
                let status = core.window_pane_status(key);
                self.pane = core.with_registry(|registry| {
                    let window = registry
                        .window(key)
                        .expect("target window is live");
                    let active = registry
                        .pane(window.active_key()?)
                        .expect("active pane is live");
                    window.adjacent_pane(registry, active, direction, status)
                });
                return self
                    .pane
                    .is_some();
            }
            _ => {}
        }

        if let Some((&sign, digits)) = text.split_first()
            && (sign == b'+' || sign == b'-')
        {
            let Some(count) = relative_count(digits) else {
                return false;
            };
            // From 1 to `INT_MAX`, so it fits the unsigned count as it is.
            let count = count as u32;
            self.pane = core.with_registry(|registry| {
                let window = registry
                    .window(
                        self.window
                            .expect("target has a window"),
                    )
                    .expect("target window is live");
                Some(
                    window.advance_pane(
                        window
                            .active_key()
                            .expect("target window has an active pane"),
                        count,
                        sign == b'+',
                    ),
                )
            });
            return true;
        }

        let window_key = self
            .window
            .expect("target has a window");
        if let Some(index) = target_index(text) {
            // From 0 to `INT_MAX`, so it fits the unsigned index as it is.
            let base = core
                .options(OptionOwner::Window(window_key))
                .number(b"pane-base-index") as u32;
            self.pane = core.with_registry(|registry| {
                registry
                    .window(window_key)
                    .expect("target window is live")
                    .pane_at_index(index as u32, base)
            });
            if self
                .pane
                .is_some()
            {
                return true;
            }
        }

        let pane = window_find_string(core, window_key, name);
        self.pane = pane;
        pane.is_some()
    }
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
impl FindState {
    /// Checks that all stored identities still form one live target in this root.
    pub(crate) fn is_valid(&self, core: &CoreState) -> bool {
        let (Some(session), Some(winlink), Some(window), Some(pane)) =
            (self.session, self.winlink, self.window, self.pane)
        else {
            return false;
        };
        core.with_registry(|registry| {
            let Some(session_state) = registry.session(session) else {
                return false;
            };
            if registry.session_key_by_name(&session_state.name) != Some(session) {
                return false;
            }
            let Some(winlink_state) = registry.winlink(winlink) else {
                return false;
            };
            if session_state
                .windows
                .get(&winlink_state.idx)
                != Some(&winlink)
                || winlink_state.window_key() != Some(window)
            {
                return false;
            }
            let Some(window) = registry.window(window) else {
                return false;
            };
            registry
                .pane(pane)
                .is_some()
                && window
                    .panes
                    .contains(&pane)
        })
    }
}
/// Copies what `source` found into `destination`, keeping the destination's
/// own flags.
pub fn cmd_find_copy_state(destination: &mut FindState, source: &FindState) {
    let flags = destination.flags;
    *destination = *source;
    destination.flags = flags;
}
/// Logs what `state` points at, one line per part, under `prefix`.
impl FindState {
    fn log(&self, core: &CoreState, prefix: &str) {
        core.with_registry(|registry| {
            match self
                .session
                .and_then(|key| registry.session(key))
            {
                Some(session) => {
                    crate::log_debug!(
                        "{prefix}: s=${} {}",
                        session
                            .id
                            .get(),
                        LogBytes(&session.name)
                    );
                }
                None => crate::log_debug!("{prefix}: s=none"),
            }
            match self
                .winlink
                .and_then(|key| registry.winlink(key))
            {
                Some(winlink) => {
                    let window = registry
                        .window_storage(
                            self.window
                                .expect("logged link has a window"),
                        )
                        .expect("logged window is live");
                    // C printed the index as unsigned, including its negative sentinel.
                    crate::log_debug!(
                        "{prefix}: wl={} {} w=@{} {}",
                        winlink.idx as u32,
                        i32::from(winlink.window_key() == self.window),
                        window
                            .id
                            .get(),
                        LogBytes(&window.name),
                    );
                }
                None => crate::log_debug!("{prefix}: wl=none"),
            }
            match self
                .pane
                .and_then(|key| registry.pane(key))
            {
                Some(pane) => crate::log_debug!(
                    "{prefix}: wp=%{}",
                    pane.id
                        .get()
                ),
                None => crate::log_debug!("{prefix}: wp=none"),
            }
        });
        if self.index == -1 {
            crate::log_debug!("{prefix}: idx=none");
        } else {
            crate::log_debug!("{prefix}: idx={}", self.index);
        }
    }

    /// Selects a session's current window, preserving the unset window-index sentinel.
    pub(crate) fn fill_from_session(&mut self, core: &CoreState, session: SessionKey, flags: FindFlags) {
        cmd_find_clear_state(self, flags);
        self.session = Some(session);
        core.with_registry(|registry| self.use_session_current(registry));
        self.log(core, "cmd_find_from_session");
    }

    /// Selects a link and its active pane without replacing the unset index.
    pub(crate) fn fill_from_winlink(&mut self, core: &CoreState, winlink: WinLinkKey, flags: FindFlags) {
        cmd_find_clear_state(self, flags);
        self.winlink = Some(winlink);
        core.with_registry(|registry| {
            let winlink = registry
                .winlink(winlink)
                .expect("target link is live");
            self.session = winlink.session_key();
            self.window = winlink.window_key();
            self.use_active_pane(registry);
        });
        self.log(core, "cmd_find_from_winlink");
    }

    /// Selects the best link showing a window in the specified session.
    pub(crate) fn fill_from_session_window(
        &mut self,
        core: &CoreState,
        session: SessionKey,
        window: WindowKey,
        flags: FindFlags,
    ) -> bool {
        cmd_find_clear_state(self, flags);
        self.session = Some(session);
        self.window = Some(window);
        let found = core.with_registry(|registry| {
            if !self.best_winlink_with_window(registry) {
                return false;
            }
            self.use_active_pane(registry);
            true
        });
        if !found {
            cmd_find_clear_state(self, flags);
            return false;
        }
        self.log(core, "cmd_find_from_session_window");
        true
    }

    /// Selects the best session containing a window and its active pane.
    pub(crate) fn fill_from_window(&mut self, core: &CoreState, window: WindowKey, flags: FindFlags) -> bool {
        cmd_find_clear_state(self, flags);
        self.window = Some(window);
        let found = core.with_registry(|registry| {
            if !self.best_session_with_window(registry) || !self.best_winlink_with_window(registry) {
                return false;
            }
            self.use_active_pane(registry);
            true
        });
        if !found {
            cmd_find_clear_state(self, flags);
            return false;
        }
        self.log(core, "cmd_find_from_window");
        true
    }

    /// Selects an explicit pane in a link, including the link's actual index.
    pub(crate) fn fill_from_winlink_pane(
        &mut self,
        core: &CoreState,
        winlink: WinLinkKey,
        pane: PaneKey,
        flags: FindFlags,
    ) {
        cmd_find_clear_state(self, flags);
        self.winlink = Some(winlink);
        core.with_registry(|registry| {
            let winlink = registry
                .winlink(winlink)
                .expect("target link is live");
            self.session = winlink.session_key();
            self.window = winlink.window_key();
            self.index = winlink.idx;
        });
        self.pane = Some(pane);
        self.log(core, "cmd_find_from_winlink_pane");
    }

    /// Selects a pane through its window's best session.
    pub(crate) fn fill_from_pane(&mut self, core: &CoreState, pane: PaneKey, flags: FindFlags) -> bool {
        let window = core.with_registry(|registry| {
            registry
                .pane(pane)
                .expect("target pane is live")
                .window_key()
                .expect("target pane has a window")
        });
        if !self.fill_from_window(core, window, flags) {
            return false;
        }
        self.pane = Some(pane);
        self.log(core, "cmd_find_from_pane");
        true
    }

    /// Selects the best available session in registry name order.
    pub(crate) fn fill_from_nothing(&mut self, core: &CoreState, flags: FindFlags) -> bool {
        cmd_find_clear_state(self, flags);
        let found = core.with_registry(|registry| {
            self.session =
                TargetFinder::new(registry).best_session(TargetFinder::new(registry).session_keys(), flags);
            let Some(session) = self.session else { return false };
            self.winlink = registry
                .session(session)
                .expect("best session is live")
                .current_key();
            self.use_winlink(registry);
            self.use_active_pane(registry);
            true
        });
        if !found {
            cmd_find_clear_state(self, flags);
            return false;
        }
        self.log(core, "cmd_find_from_nothing");
        true
    }

    /// Selects an attached client's current target, then its containing session, then the best session.
    pub(crate) fn fill_from_client(
        &mut self,
        core: &CoreState,
        client: Option<ClientKey>,
        flags: FindFlags,
    ) -> bool {
        let Some(client) = client else {
            return self.fill_from_nothing(core, flags);
        };
        cmd_find_clear_state(self, flags);
        let found = core.with_registry(|registry| {
            let client = registry
                .client(client)
                .expect("target client is live");
            self.session = client.session_key();
            if self
                .session
                .is_none()
            {
                let Some(inside) = TargetFinder::new(registry).inside_pane(client) else {
                    return false;
                };
                self.window = registry
                    .pane(inside)
                    .expect("inside pane is live")
                    .window_key();
                if !self.best_session_with_window(registry) {
                    return false;
                }
            }
            // A containing pane selects its session, not its own window.
            self.use_session_current(registry);
            true
        });
        if !found {
            return self.fill_from_nothing(core, flags);
        }
        self.log(core, "cmd_find_from_client");
        true
    }

    /// Selects a mouse pane without assigning a window index.
    pub(crate) fn fill_from_mouse(&mut self, core: &CoreState, mouse: &MouseEvent, flags: FindFlags) -> bool {
        cmd_find_clear_state(self, flags);
        let Some((pane, session, winlink)) = crate::command::cmd::cmd_mouse_pane(core, mouse) else {
            return false;
        };
        self.session = Some(session);
        self.winlink = Some(winlink);
        self.pane = Some(pane);
        self.window = core.with_registry(|registry| {
            registry
                .winlink(winlink)
                .expect("mouse link is live")
                .window_key()
        });
        self.log(core, "cmd_find_from_mouse");
        true
    }
}
/// Resolves an optional byte target without C-string storage or pointer outputs.
pub(crate) fn find_target_bytes(
    core: &CoreState,
    item: QueueItemId,
    current: FindState,
    target: Option<&[u8]>,
    kind: TargetKind,
    mut flags: FindFlags,
) -> Result<FindState, CmdError> {
    if flags.contains(FindFlags::CAN_FAIL) {
        flags |= FindFlags::QUIET;
    }
    let target = target.map(crate::platform::bytes::c_string_bytes);
    crate::log_debug!(
        "cmd_find_target: target {}, type {}, item {}, flags {}",
        LogBytes(target.unwrap_or(b"none")),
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
            if !current.is_valid(core) {
                crate::fatalx!("invalid current find state");
            }
            state.resolve(core, item, &current, target.unwrap_or_default(), kind)
        }
        None => Err(TargetNotFound),
    };

    match resolved {
        Ok(()) => {
            state.log(core, "cmd_find_target");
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
fn cmd_find_pick_current(
    core: &CoreState,
    item: QueueItemId,
    current: FindState,
    flags: FindFlags,
) -> Option<FindState> {
    if server_check_marked(core) != 0 && flags.contains(FindFlags::DEFAULT_MARKED) {
        crate::log_debug!("cmd_find_target: current is marked pane");
        return Some(marked_pane_state(core));
    }
    if current.is_valid(core) {
        crate::log_debug!("cmd_find_target: current is from queue");
        return Some(current);
    }
    let mut from_client = FindState::default();
    if from_client.fill_from_client(
        core,
        CommandQueues::new(core)
            .item(item)
            .client_key(),
        flags,
    ) {
        crate::log_debug!("cmd_find_target: current is from client");
        return Some(from_client);
    }
    cmd_find_report(core, item, flags, |message| message.bytes(b"no current target"));
    None
}

/// Reports a failed lookup, unless `flags` ask for quiet.
fn cmd_find_report(
    core: &CoreState,
    item: QueueItemId,
    flags: FindFlags,
    build: impl FnOnce(&mut ByteWriter),
) -> TargetNotFound {
    if !flags.contains(FindFlags::QUIET) {
        CommandQueues::new(core)
            .item(item)
            .error_fmt(build);
    }
    TargetNotFound
}

/// Resolves `target` into `state`, relative to `current`: the current
/// state itself, the client's (`@`), the mouse's (`=`), the marked pane
/// (`~`), or the parts the target names.
impl FindState {
    fn resolve(
        &mut self,
        core: &CoreState,
        item: QueueItemId,
        current: &FindState,
        target: &[u8],
        kind: TargetKind,
    ) -> Result<(), TargetNotFound> {
        match target {
            b"" => {
                self.use_current(current);
                Ok(())
            }
            b"@" | b"{active}" | b"{current}" => {
                let client = CommandQueues::new(core)
                    .item(item)
                    .client_key();
                let session = core.with_registry(|registry| {
                    registry
                        .client(client?)?
                        .session_key()
                });
                let Some(session) = session else {
                    // Reported even when quiet.
                    CommandQueues::new(core)
                        .item(item)
                        .error_fmt(|message| message.bytes(b"no current client"));
                    return Err(TargetNotFound);
                };
                core.with_registry(|registry| {
                    self.winlink = registry
                        .session(session)
                        .expect("current session is live")
                        .current_key();
                    let winlink = registry
                        .winlink(
                            self.winlink
                                .expect("current session has a link"),
                        )
                        .expect("current link is live");
                    self.window = winlink.window_key();
                    self.use_active_pane(registry);
                });
                Ok(())
            }
            b"=" | b"{mouse}" => self.resolve_mouse_target(core, item, kind),
            b"~" | b"{marked}" => {
                if server_check_marked(core) == 0 {
                    return Err(cmd_find_report(core, item, self.flags, |message| {
                        message.bytes(b"no marked target")
                    }));
                }
                let marked = marked_pane_state(core);
                cmd_find_copy_state(self, &marked);
                Ok(())
            }
            _ => self.resolve_parts(core, item, current, target, kind),
        }
    }

    /// Copies the current state; a window index target leaves the index unset.
    fn use_current(&mut self, current: &FindState) {
        cmd_find_copy_state(self, current);
        let flags = self.flags;
        if flags.contains(FindFlags::WINDOW_INDEX) {
            self.index = -1;
        }
    }

    /// Resolves the mouse target: the pane under the mouse for a pane target,
    /// otherwise its window (or its session's current one) and active pane.
    fn resolve_mouse_target(
        &mut self,
        core: &CoreState,
        item: QueueItemId,
        kind: TargetKind,
    ) -> Result<(), TargetNotFound> {
        let state = CommandQueues::new(core)
            .item(item)
            .state();
        let mouse = state.mouse_event();
        if kind == TargetKind::Pane {
            let (session, target) =
                core.with_registry(|registry| TargetFinder::new(registry).mouse_pane(&mouse));
            if let Some(session) = session {
                self.session = Some(session);
            }
            self.winlink = target.map(|(winlink, _)| winlink);
            self.pane = target.map(|(_, pane)| pane);
            if let Some((winlink, _)) = target {
                self.window = core.with_registry(|registry| {
                    registry
                        .winlink(winlink)
                        .expect("mouse link is live")
                        .window_key()
                });
                return Ok(());
            }
        }
        core.with_registry(|registry| {
            let (session, winlink) = TargetFinder::new(registry).mouse_window(&mouse);
            if let Some(session) = session {
                self.session = Some(session);
            }
            self.winlink = winlink.or_else(|| {
                registry
                    .session(self.session?)
                    .and_then(Session::current_key)
            });
            if let Some(winlink) = self.winlink {
                self.window = registry
                    .winlink(winlink)
                    .expect("mouse link is live")
                    .window_key();
                self.use_active_pane(registry);
            }
        });
        if self
            .pane
            .is_none()
        {
            return Err(cmd_find_report(core, item, self.flags, |message| message.bytes(b"no mouse target")));
        }
        Ok(())
    }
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
impl FindState {
    fn resolve_parts(
        &mut self,
        core: &CoreState,
        item: QueueItemId,
        current: &FindState,
        target: &[u8],
        kind: TargetKind,
    ) -> Result<(), TargetNotFound> {
        // Step 1: split the target.
        let spec = TargetSpec::parse(target, kind);
        if spec.exact_session {
            self.flags |= FindFlags::EXACT_SESSION;
        }
        if spec.exact_window {
            self.flags |= FindFlags::EXACT_WINDOW;
        }
        let flags = self.flags;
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
            crate::log_debug!("cmd_find_target: target {} is {}", LogBytes(target), LogBytes(&named),);
        }
        if pane.is_some() && flags.contains(FindFlags::WINDOW_INDEX) {
            return Err(cmd_find_report(core, item, flags, |message| message.bytes(b"can't specify pane here")));
        }

        // Step 2: a session first, then a window and pane inside it; without a
        // session, a window or pane may fall back as the spec allows.
        if let Some(session) = session
            && !self.get_session(core, session)
        {
            return Err(cmd_find_report(core, item, flags, |message| {
                message.bytes(b"can't find session: ");
                message.bytes(session);
            }));
        }
        let lookup = match (session, window, pane) {
            (Some(_), None, None) => {
                self.index = -1;
                core.with_registry(|registry| self.use_session_current(registry));
                PartsLookup::Found
            }
            (Some(_), Some(window), None) => {
                if self.get_window_with_session(core, window) {
                    core.with_registry(|registry| self.use_active_pane(registry));
                    PartsLookup::Found
                } else {
                    PartsLookup::MissingWindow(window)
                }
            }
            (Some(_), None, Some(pane)) => {
                if self.get_pane_with_session(core, pane) {
                    PartsLookup::Found
                } else {
                    PartsLookup::MissingPane(pane)
                }
            }
            (Some(_), Some(window), Some(pane)) => {
                if !self.get_window_with_session(core, window) {
                    PartsLookup::MissingWindow(window)
                } else if self.get_pane_with_window(core, pane) {
                    PartsLookup::Found
                } else {
                    PartsLookup::MissingPane(pane)
                }
            }
            (None, Some(window), Some(pane)) => {
                if !self.get_window(core, current, window, spec.window_only) {
                    PartsLookup::MissingWindow(window)
                } else if self.get_pane_with_window(core, pane) {
                    PartsLookup::Found
                } else {
                    PartsLookup::MissingPane(pane)
                }
            }
            (None, Some(window), None) => {
                if self.get_window(core, current, window, spec.window_only) {
                    core.with_registry(|registry| self.use_active_pane(registry));
                    PartsLookup::Found
                } else {
                    PartsLookup::MissingWindow(window)
                }
            }
            (None, None, Some(pane)) => {
                if self.get_pane(core, current, pane, spec.pane_only) {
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
                self.use_current(current);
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
    fn use_active_pane(&mut self, registry: &ModelRegistry) {
        let Some(key) = self.winlink else {
            return;
        };
        self.pane = {
            let winlink = registry
                .winlink(key)
                .expect("resolved winlink is live");
            let window_key = winlink
                .window_key()
                .expect("resolved winlink has a window");
            let window = registry
                .window(window_key)
                .expect("resolved winlink's window is live");
            window.active_key()
        };
    }
}

/// The attached client `target` names (see [`client_target_matches`]), or
/// the current one when `target` is absent. Unless `quiet`, a miss is reported.
pub(super) fn find_client(
    core: &CoreState,
    item: QueueItemId,
    target: Option<&[u8]>,
    quiet: bool,
) -> Option<ClientKey> {
    let name = target
        .map(crate::platform::bytes::c_string_bytes)
        .map(client_target_name);
    let current = CommandQueues::new(core)
        .item(item)
        .client_key();
    let key = core.with_registry(|registry| match name {
        Some(name) => TargetFinder::new(registry).client_target(name),
        None => TargetFinder::new(registry).current_client(current),
    });
    if key.is_none() && !quiet {
        CommandQueues::new(core)
            .item(item)
            .error_fmt(|message| {
                if let Some(name) = name {
                    message.bytes(b"can't find client: ");
                    message.bytes(name);
                } else {
                    message.bytes(b"no current client");
                }
            });
    }
    let found = core.with_registry(|registry| {
        key.and_then(|key| registry.client(key))
            .map_or(ptr::null(), ptr::from_ref)
    });
    if let Some(name) = name {
        crate::log_debug!("cmd_find_client: target {}, return {}", LogBytes::new(name), CPointer(found));
    } else {
        crate::log_debug!("cmd_find_current_client: no target, return {}", CPointer(found));
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::core::CoreState;
    use crate::app::server_client::Client;
    use crate::config::options::{OptionScope, OptionStore};
    use crate::environment::Environment;
    use crate::mux::session::{SessionFlags, SessionTime};

    mod parts {
        use super::*;

        /// Given empty and populated targets, when borrowed through the registry, then only stored parts resolve.
        #[test]
        fn parts_resolve_through_the_registry() {
            // Given
            let core = crate::app::core::test_core();
            core.with_registry_mut(|registry| {
                let mut target = FindState::EMPTY;
                assert!(
                    target
                        .session_in(registry)
                        .is_none()
                );
                assert!(
                    target
                        .winlink_in(registry)
                        .is_none()
                );
                assert!(
                    target
                        .window_in(registry)
                        .is_none()
                );
                assert!(
                    target
                        .pane_in(registry)
                        .is_none()
                );
                let session = insert_session(registry, &core, b"parts", 0, 0);
                let winlink = link_window(registry, &core, session, 0, b"window");
                let link = registry
                    .winlink(winlink)
                    .unwrap();
                let window = link
                    .window_key()
                    .unwrap();
                let window_state = registry
                    .window(window)
                    .unwrap();
                let pane = window_state
                    .active_key()
                    .unwrap();

                // When / Then
                target.set_pane(registry.pane(pane));
                assert_eq!(
                    target
                        .pane_in(registry)
                        .and_then(|pane| pane.key),
                    Some(pane)
                );
                assert!(
                    target
                        .window_in(registry)
                        .is_none(),
                    "pane selection must not infer its window"
                );
                target.set_session(registry.session(session));
                target.set_winlink(registry.winlink(winlink));
                target.set_window(registry.window(window));
                assert_eq!(
                    target
                        .session_in(registry)
                        .and_then(|session| session.key),
                    Some(session)
                );
                assert_eq!(
                    target
                        .winlink_in(registry)
                        .and_then(|winlink| winlink.key),
                    Some(winlink)
                );
                assert_eq!(
                    target
                        .window_in(registry)
                        .and_then(|window| window.key),
                    Some(window)
                );

                // Retained storage still resolves after public window identity disappears.
                registry
                    .window_mut(window)
                    .unwrap()
                    .destroyed = true;
                assert!(
                    registry
                        .window(window)
                        .is_none()
                );
                assert_eq!(
                    target
                        .window_in(registry)
                        .and_then(|window| window.key),
                    Some(window)
                );

                // A saved key survives removal, but must not resolve to freed storage.
                assert_eq!(registry.unpin_pane(pane), Ok(0));
                drop(
                    registry
                        .remove_pane(pane)
                        .unwrap(),
                );
                assert_eq!(target.pane_key(), Some(pane));
                assert!(
                    target
                        .pane_in(registry)
                        .is_none()
                );
            });
        }

        /// Given a copied target, when its parts are cleared, then the original and metadata stay unchanged.
        #[test]
        fn clearing_parts_keeps_the_copied_target_and_metadata() {
            // Given
            let core = crate::app::core::test_core();
            core.with_registry_mut(|registry| {
                let session = insert_session(registry, &core, b"copied", 0, 0);
                let winlink = link_window(registry, &core, session, 3, b"window");
                let link = registry
                    .winlink(winlink)
                    .unwrap();
                let window = link
                    .window_key()
                    .unwrap();
                let window_state = registry
                    .window(window)
                    .unwrap();
                let pane = window_state
                    .active_key()
                    .unwrap();
                let mut target = FindState::EMPTY;
                target.set_session(registry.session(session));
                target.set_winlink(registry.winlink(winlink));
                target.set_window(registry.window(window));
                target.set_pane(registry.pane(pane));
                target.flags = FindFlags::QUIET | FindFlags::WINDOW_INDEX;
                target.index = 3;
                let mut cleared = target;

                // When
                cleared.set_session(None);
                cleared.set_winlink(None);
                cleared.set_window(None);
                cleared.set_pane(None);

                // Then
                assert_eq!(cleared.session_key(), None);
                assert_eq!(cleared.winlink_key(), None);
                assert_eq!(cleared.window_key(), None);
                assert_eq!(cleared.pane_key(), None);
                assert!(
                    cleared
                        .session_in(registry)
                        .is_none()
                );
                assert!(
                    cleared
                        .winlink_in(registry)
                        .is_none()
                );
                assert!(
                    cleared
                        .window_in(registry)
                        .is_none()
                );
                assert!(
                    cleared
                        .pane_in(registry)
                        .is_none()
                );
                assert_eq!(cleared.flags, target.flags);
                assert_eq!(cleared.index, target.index);
                assert_eq!(target.session_key(), Some(session));
                assert_eq!(target.winlink_key(), Some(winlink));
                assert_eq!(target.window_key(), Some(window));
                assert_eq!(target.pane_key(), Some(pane));
            });
        }
    }

    mod selection {
        use super::*;

        /// Given equally active sessions, when candidates are compared, then the first candidate wins the tie.
        #[test]
        fn equal_activity_keeps_the_first_candidate() {
            // Given
            let core = crate::app::core::test_core();
            core.with_registry_mut(|registry| {
                let first = insert_session(registry, &core, b"first", 0, 7);
                let second = insert_session(registry, &core, b"second", 0, 7);
                link_window(registry, &core, first, 0, b"one");
                link_window(registry, &core, second, 0, b"two");

                // When / Then
                assert_eq!(
                    TargetFinder::new(registry).best_session([first, second], FindFlags::empty()),
                    Some(first)
                );
                assert_eq!(
                    TargetFinder::new(registry).best_session([second, first], FindFlags::empty()),
                    Some(second)
                );
            });
        }
    }

    mod target_sources {
        use super::*;

        /// Given a complete target, when its pane leaves the window, then validation rejects the stored keys.
        #[test]
        fn validation_rejects_panes_removed_from_the_target_window() {
            // Given
            let core = crate::app::core::test_core();
            let (winlink, pane) = core.with_registry_mut(|registry| {
                let session = insert_session(registry, &core, b"validation", 0, 0);
                let winlink = link_window(registry, &core, session, 0, b"window");
                let window = registry
                    .winlink(winlink)
                    .unwrap()
                    .window_key()
                    .unwrap();
                let pane = registry
                    .window(window)
                    .unwrap()
                    .active_key()
                    .unwrap();
                (winlink, pane)
            });
            let mut target = FindState::default();
            target.fill_from_winlink_pane(&core, winlink, pane, FindFlags::empty());
            assert!(target.is_valid(&core), "complete target was rejected");

            // When
            core.with_registry_mut(|registry| {
                registry.detach_pane_index(pane);
                registry
                    .unpin_pane(pane)
                    .unwrap();
                assert!(
                    registry
                        .remove_pane(pane)
                        .is_some(),
                    "fixture pane was retained"
                );
            });

            // Then
            assert!(!target.is_valid(&core), "removed pane still validated");
            assert!(!FindState::default().is_valid(&core), "empty target validated");
        }

        /// Given a copied target, when its pane is removed, then its identity stays stored but no longer resolves.
        #[test]
        fn copied_targets_do_not_rebind_removed_panes() {
            // Given
            let core = crate::app::core::test_core();
            let (session, winlink, window, pane) = core.with_registry_mut(|registry| {
                let session = insert_session(registry, &core, b"identity", 0, 0);
                let winlink = link_window(registry, &core, session, 3, b"window");
                let window = registry
                    .winlink(winlink)
                    .unwrap()
                    .window_key()
                    .unwrap();
                let pane = registry
                    .window(window)
                    .unwrap()
                    .active_key()
                    .unwrap();
                (session, winlink, window, pane)
            });
            let mut state = FindState::default();
            state.fill_from_winlink_pane(&core, winlink, pane, FindFlags::QUIET);
            let copied = state;

            // When
            core.with_registry_mut(|registry| {
                registry.detach_pane_index(pane);
                registry
                    .unpin_pane(pane)
                    .unwrap();
                assert!(
                    registry
                        .remove_pane(pane)
                        .is_some(),
                    "fixture pane was retained"
                );
            });

            // Then
            assert_eq!(copied.session_key(), Some(session));
            assert_eq!(copied.winlink_key(), Some(winlink));
            assert_eq!(copied.window_key(), Some(window));
            assert_eq!(copied.pane_key(), Some(pane));
            assert!(
                core.with_registry(|registry| copied
                    .pane_in(registry)
                    .is_none()),
                "removed pane resolved"
            );
            assert_eq!(copied.index, 3);
            assert_eq!(copied.flags, FindFlags::QUIET);
        }

        /// Given a registered session and link, when each target source is selected, then index sentinels stay exact.
        #[test]
        fn source_kinds_keep_their_window_index_contract() {
            // Given
            let core = crate::app::core::test_core();
            let (session, winlink, window, pane) = core.with_registry_mut(|registry| {
                let session = insert_session(registry, &core, b"source", 0, 0);
                let winlink = link_window(registry, &core, session, 7, b"window");
                let window = registry
                    .winlink(winlink)
                    .unwrap()
                    .window_key()
                    .unwrap();
                let pane = registry
                    .window(window)
                    .unwrap()
                    .active_key()
                    .unwrap();
                (session, winlink, window, pane)
            });
            let flags = FindFlags::QUIET;
            let mut state = FindState::default();

            // When / Then
            state.fill_from_session(&core, session, flags);
            assert_eq!(state.index, -1, "session source keeps the unset index");
            state.fill_from_winlink(&core, winlink, flags);
            assert_eq!(state.index, -1, "link source keeps the unset index");
            state.fill_from_winlink_pane(&core, winlink, pane, flags);
            assert_eq!(state.index, 7, "explicit link and pane select the link index");
            assert!(state.fill_from_window(&core, window, flags));
            assert_eq!(state.index, 7, "window source selects its matching link index");
            assert!(state.fill_from_pane(&core, pane, flags));
            assert_eq!(state.pane_key(), Some(pane), "pane source retains the named pane");
            assert!(state.fill_from_session_window(&core, session, window, flags));
            assert!(state.fill_from_client(&core, None, flags), "clientless source selects the best session");
            assert_eq!(state.index, 7, "best-session source takes its current link index");
            assert_eq!(state.flags, flags, "source selection preserves requested flags");
        }

        /// Given a mouse naming another window's pane, when selected, then it fails and clears the target.
        #[test]
        fn mouse_panes_cannot_cross_window_membership() {
            // Given
            let core = crate::app::core::test_core();
            let mouse = core.with_registry_mut(|registry| {
                let session = insert_session(registry, &core, b"mouse", 0, 0);
                let first = link_window(registry, &core, session, 0, b"first");
                let second = link_window(registry, &core, session, 1, b"second");
                let first_window = registry
                    .winlink(first)
                    .unwrap()
                    .window_key()
                    .unwrap();
                let second_window = registry
                    .winlink(second)
                    .unwrap()
                    .window_key()
                    .unwrap();
                let pane = registry
                    .window(second_window)
                    .unwrap()
                    .active_key()
                    .unwrap();
                MouseEvent {
                    valid: true,
                    session_id: registry
                        .session(session)
                        .unwrap()
                        .id
                        .get() as i32,
                    window_id: registry
                        .window(first_window)
                        .unwrap()
                        .id
                        .get() as i32,
                    pane_id: registry
                        .pane(pane)
                        .unwrap()
                        .id
                        .get() as i32,
                    ..MouseEvent::default()
                }
            });
            let mut state = FindState::default();

            // When
            let found = state.fill_from_mouse(&core, &mouse, FindFlags::QUIET);

            // Then
            assert!(!found, "foreign pane unexpectedly became a mouse target");
            assert_eq!(cmd_find_empty_state(&state), 1, "failed mouse selection must clear all objects");
            assert_eq!(state.index, -1, "failed mouse selection keeps the unset index");
            assert_eq!(state.flags, FindFlags::QUIET, "failed selection keeps caller flags");
        }
    }

    mod errors {
        use super::*;
        use crate::platform::bytes::build_c_string_or_fatal;

        /// Given a current session, when session, window or pane lookup fails, then diagnostics retain raw bytes.
        #[test]
        fn missing_target_messages_preserve_the_named_part() {
            crate::app::driver::run_role(|| async {
                // Given
                let owner = crate::app::core::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::app::driver::RoleDriver::start(owner).unwrap();
                core.with_config_state(|state| state.set_finished(true));
                let definition = crate::config::options::OptionDef::find(b"message-limit").unwrap();
                {
                    let mut options = core
                        .global_options()
                        .borrow_mut();
                    options.set_default(core, definition);
                    options.set_number(b"message-limit", 100);
                }
                let current = core.with_registry_mut(|registry| {
                    let session = insert_session(registry, core, b"live", 0, 0);
                    link_window(registry, core, session, 0, b"window");
                    let mut current = FindState {
                        session: Some(session),
                        ..FindState::default()
                    };
                    current.use_session_current(registry);
                    current
                });
                let item = CommandQueues::new(core).append(
                    None,
                    crate::command::cmd_queue::QueueItemBatch::callback(b"errors", |_, _| {
                        Ok(crate::command::cmd::CmdFlow::Normal)
                    }),
                );

                for (target, expected) in [
                    (c"missing".to_bytes(), b"message: can't find session: missing".as_slice()),
                    (b"live:missing".as_slice(), b"message: can't find window: missing"),
                    (b"live:window.\xff".as_slice(), b"message: can't find pane: \xff"),
                ] {
                    // When
                    let target = build_c_string_or_fatal(|output| output.bytes(target));
                    let mut state = FindState::default();
                    let result =
                        state.resolve_parts(core, item, &current, target.to_bytes(), TargetKind::Session);

                    // Then
                    assert!(result.is_err(), "missing target unexpectedly resolved");
                    let messages = crate::app::server::server_messages_newest_first(core);
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        expected,
                        "diagnostic bytes changed"
                    );
                }
                // When / Then: draining the callback releases the test's queue item.
                assert_eq!(crate::command::cmd_queue::cmdq_next(None, &mut driver.io_context()), 1);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
    }

    fn insert_session(
        registry: &mut ModelRegistry,
        core: &CoreState,
        name: &[u8],
        attached: u32,
        time: i64,
    ) -> SessionKey {
        let session = Box::new(Session {
            id: registry.allocate_session_id(),
            model: Some(core.handle()),
            key: None,
            name: BString::from(name),
            cwd: None,
            creation_time: SessionTime::default(),
            last_attached_time: SessionTime::default(),
            activity_time: SessionTime {
                tv_sec: time,
                tv_usec: 0,
            },
            lock_deadline_order: None,
            curw: None,
            lastw: Vec::new(),
            windows: Default::default(),
            statusat: 0,
            statuslines: 0,
            options: Box::new(OptionStore::new(Some(OptionScope::SESSION))),
            flags: SessionFlags::empty(),
            attached,
            tio: None,
            environ: Box::<Environment>::default(),
        });
        let key = registry
            .try_insert_session(session)
            .unwrap_or_else(|_| panic!("session fixture"));
        registry
            .session_mut(key)
            .unwrap()
            .key = Some(key);
        assert_eq!(registry.index_session(key), None);
        key
    }

    fn link_window(
        registry: &mut ModelRegistry,
        core: &CoreState,
        session: SessionKey,
        index: i32,
        name: &[u8],
    ) -> WinLinkKey {
        let mut window = Box::new(crate::mux::window::window_empty());
        window.id = registry.allocate_window_id();
        window.name = BString::from(name);
        window.model = Some(core.handle());
        window.sx = 80;
        window.sy = 24;
        window
            .options
            .set_number(b"pane-base-index", 1);
        window
            .options
            .set_number(b"pane-border-status", 0);
        for _ in 0..3 {
            let mut pane = Box::new(Pane::empty());
            pane.id = registry.allocate_pane_id();
            pane.model = Some(core.handle());
            let key = registry
                .try_insert_pane(pane)
                .unwrap_or_else(|_| panic!("pane fixture"));
            registry
                .pane_mut(key)
                .unwrap()
                .key = Some(key);
            assert_eq!(registry.index_pane(key), None);
            if window
                .active_key()
                .is_none()
            {
                window.set_active(Some(key));
            }
            window
                .panes
                .push(key);
            window
                .z_order
                .push(key);
        }
        let panes = window
            .panes
            .clone();
        window
            .last_panes
            .push(panes[1]);
        let window = registry
            .try_insert_window(window)
            .unwrap_or_else(|_| panic!("window fixture"));
        registry
            .window_mut(window)
            .unwrap()
            .key = Some(window);
        assert_eq!(registry.index_window(window), None);
        for key in panes {
            registry
                .pane_mut(key)
                .unwrap()
                .window = Some(window);
        }
        let link = Box::new(WinLink {
            idx: index,
            model: core.handle(),
            key: None,
            session,
            window_key: Some(window),
            flags: 0,
        });
        let link = registry
            .try_insert_winlink(link)
            .unwrap_or_else(|_| panic!("link fixture"));
        registry
            .winlink_mut(link)
            .unwrap()
            .key = Some(link);
        registry
            .window_mut(window)
            .unwrap()
            .winlinks
            .push(link);
        let owner = registry
            .session_mut(session)
            .unwrap();
        owner
            .windows
            .insert(index, link);
        if owner
            .curw
            .is_none()
        {
            owner.curw = Some(link);
        }
        link
    }

    #[test]
    fn session_lookup_keeps_exact_prefix_pattern_id_and_client_precedence() {
        let core = crate::app::core::test_core();
        core.with_registry_mut(|registry| {
            let alpha = insert_session(registry, &core, b"alpha", 0, 1);
            let alpine = insert_session(registry, &core, b"alpine", 0, 2);
            let raw = insert_session(registry, &core, b"\xff", 0, 3);
            let flags = FindFlags::empty();
            assert_eq!(TargetFinder::new(registry).session_target(b"alpha", flags), Ok(alpha));
            assert_eq!(TargetFinder::new(registry).session_target(b"alph", flags), Ok(alpha));
            assert_eq!(TargetFinder::new(registry).session_target(b"al", flags), Err(FindError::Ambiguous));
            assert_eq!(TargetFinder::new(registry).session_target(b"al*", flags), Err(FindError::Ambiguous));
            assert_eq!(TargetFinder::new(registry).session_target(b"*ne", flags), Ok(alpine));
            assert_eq!(
                TargetFinder::new(registry).session_target(b"alph", FindFlags::EXACT_SESSION),
                Err(FindError::Missing)
            );
            assert_eq!(TargetFinder::new(registry).session_target(b"$0", flags), Ok(alpha));
            assert_eq!(
                TargetFinder::new(registry).session_target(b"$4294967296", flags),
                Err(FindError::Missing)
            );
            assert_eq!(TargetFinder::new(registry).session_target(b"\xff", flags), Ok(raw));
            let mut client = Box::new(Client::empty());
            client.set_session(registry.session(alpine));
            client.name = Some(BString::from(b"alph"));
            let client = registry
                .try_insert_client(client)
                .unwrap_or_else(|_| panic!("client fixture"));
            assert_eq!(TargetFinder::new(registry).client_target(b"alph:"), Some(client));
            assert_eq!(
                TargetFinder::new(registry).session_target(b"alph", FindFlags::EXACT_SESSION),
                Ok(alpine)
            );
        });
    }

    #[test]
    fn best_session_filters_invalid_and_prefers_unattached_before_recency() {
        let core = crate::app::core::test_core();
        core.with_registry_mut(|registry| {
            let older = insert_session(registry, &core, b"older", 0, 1);
            let newer = insert_session(registry, &core, b"newer", 1, 9);
            let invalid = insert_session(registry, &core, b"invalid", 0, 20);
            link_window(registry, &core, older, 0, b"one");
            link_window(registry, &core, newer, 0, b"two");
            assert_eq!(
                TargetFinder::new(registry).best_session([invalid, older, newer], FindFlags::empty()),
                Some(newer)
            );
            assert_eq!(
                TargetFinder::new(registry).best_session([invalid, older, newer], FindFlags::PREFER_UNATTACHED),
                Some(older)
            );
            registry.detach_session_indices(older);
            assert_eq!(TargetFinder::new(registry).best_session([older, invalid], FindFlags::empty()), None);
        });
    }

    #[test]
    fn window_lookup_preserves_index_offsets_specials_and_ambiguous_partial_state() {
        let core = crate::app::core::test_core();
        let (session, first, second, last) = core.with_registry_mut(|registry| {
            let session = insert_session(registry, &core, b"session", 0, 0);
            let first = link_window(registry, &core, session, 2, b"alpha");
            let second = link_window(registry, &core, session, 5, b"alpine");
            let last = link_window(registry, &core, session, 9, b"omega");
            registry
                .session_mut(session)
                .unwrap()
                .lastw
                .push(second);
            (session, first, second, last)
        });
        let mut state = FindState {
            session: Some(session),
            ..FindState::default()
        };
        for (name, link) in [
            (b"+".as_slice(), second),
            (b"-", last),
            (b"!", second),
            (b"^", first),
            (b"$", last),
            (b"5", second),
            (b"ome*", last),
        ] {
            assert!(state.get_window_with_session(&core, name));
            assert_eq!(state.winlink, Some(link));
        }
        assert!(!state.get_window_with_session(&core, b"al"));
        assert_eq!(state.winlink, Some(first));
        state.flags = FindFlags::EXACT_WINDOW;
        assert!(!state.get_window_with_session(&core, b"ome"));
        assert!(state.get_window_with_session(&core, b"omega"));
        state.flags = FindFlags::WINDOW_INDEX;
        assert!(state.get_window_with_session(&core, b"+7"));
        assert_eq!(state.index, 9);
        assert_eq!(state.winlink, Some(first));
        assert!(state.get_window_with_session(&core, b"3"));
        assert_eq!(state.index, 3);
        assert_eq!(state.winlink, None);
        assert!(!state.get_window_with_session(&core, b"-3"));
    }

    #[test]
    fn pane_lookup_preserves_base_index_offset_history_id_and_membership() {
        let core = crate::app::core::test_core();
        let (window, panes, other) = core.with_registry_mut(|registry| {
            let session = insert_session(registry, &core, b"session", 0, 0);
            let link = link_window(registry, &core, session, 0, b"window");
            let window = registry
                .winlink(link)
                .unwrap()
                .window_key()
                .unwrap();
            let panes: Vec<_> = registry
                .window(window)
                .unwrap()
                .pane_keys()
                .collect();
            let other = link_window(registry, &core, session, 1, b"other");
            let other = registry
                .winlink(other)
                .unwrap()
                .window_key()
                .unwrap();
            (window, panes, other)
        });
        let mut state = FindState {
            window: Some(window),
            ..FindState::default()
        };
        for (name, pane) in [
            (b"1".as_slice(), panes[0]),
            (b"+", panes[1]),
            (b"-", panes[2]),
            (b"+3", panes[0]),
            (b"!", panes[1]),
            (b"%2", panes[2]),
        ] {
            assert!(state.get_pane_with_window(&core, name));
            assert_eq!(state.pane, Some(pane));
        }
        state.window = Some(other);
        assert!(!state.get_pane_with_window(&core, b"%2"));
        assert_eq!(state.pane, Some(panes[2]));
        assert!(!state.get_pane_with_window(&core, b"+0"));
    }

    #[test]
    fn pane_direction_targets_use_geometry_and_wrap_at_the_window_edge() {
        let core = crate::app::core::test_core();
        let (window, panes) = core.with_registry_mut(|registry| {
            let session = insert_session(registry, &core, b"session", 0, 0);
            let link = link_window(registry, &core, session, 0, b"window");
            let window = registry
                .winlink(link)
                .unwrap()
                .window_key()
                .unwrap();
            let panes: Vec<_> = registry
                .window(window)
                .unwrap()
                .pane_keys()
                .collect();
            for (&key, (x, width)) in panes
                .iter()
                .zip([(0, 20), (21, 20), (42, 38)])
            {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.xoff = x;
                pane.sx = width;
                pane.sy = 24;
            }
            (window, panes)
        });
        let mut state = FindState {
            window: Some(window),
            ..FindState::default()
        };
        assert!(state.get_pane_with_window(&core, b"{right-of}"));
        assert_eq!(state.pane, Some(panes[1]));
        assert!(state.get_pane_with_window(&core, b"{left-of}"));
        assert_eq!(state.pane, Some(panes[2]));
        assert!(!state.get_pane_with_window(&core, b"{up-of}"));
        assert_eq!(state.pane, None);
    }

    #[test]
    fn best_client_filters_sessions_preserves_ties_and_ignores_detached_clients() {
        let core = crate::app::core::test_core();
        core.with_registry_mut(|registry| {
            let attached = insert_session(registry, &core, b"attached", 1, 1);
            let other = insert_session(registry, &core, b"other", 0, 2);
            let mut keys = Vec::new();
            for (session, seconds) in [(attached, 1), (attached, 1), (other, 2)] {
                let mut client = Box::new(Client::empty());
                client.set_session(registry.session(session));
                client
                    .activity_time
                    .tv_sec = seconds;
                let key = registry
                    .try_insert_client(client)
                    .unwrap_or_else(|_| panic!("client fixture"));
                keys.push(key);
            }
            assert_eq!(TargetFinder::new(registry).best_client(attached), Some(keys[0]));
            assert_eq!(TargetFinder::new(registry).best_client(other), Some(keys[2]));
            assert!(registry.detach_client(keys[2]));
            assert_eq!(TargetFinder::new(registry).best_client(other), Some(keys[0]));
        });
    }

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
