use crate::app::log::LogBytes;
use crate::app::server::{clients, marked_pane, server_check_marked};
pub use crate::app::server_client::client;
use crate::command::cmd::{cmd_mouse_pane, cmd_mouse_window};
use crate::environment::{self as environment, EnvironmentValue};
pub use crate::mux::session::session;
use crate::mux::session::{
    session_alive, session_find, session_find_by_id_str, session_has, sessions_first, sessions_next,
};
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_find_by_id_str, window_find_string, window_has_pane, window_pane_at_index,
    window_pane_find_by_id_str, window_pane_find_down, window_pane_find_left, window_pane_find_right,
    window_pane_find_up, window_pane_next_by_number, window_pane_previous_by_number, window_pane_tree_first,
    window_pane_tree_next, winlink_find_by_index, winlink_next_by_number, winlink_previous_by_number,
    winlinks_first, winlinks_last, winlinks_next,
};
use crate::platform::bytes::ByteWriter;
use crate::platform::compat::strtonum::strtonum_bytes;
use crate::terminal::tty_keys::MouseEvent;
use bstr::ByteSlice;
use std::ffi::{CStr, CString};
use std::fmt;

pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_current, cmdq_get_event};
pub use crate::platform::libc_bindings::u_int;
use crate::platform::libc_bindings::{INT_MAX, fnmatch};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct cmd_find_state {
    pub flags: FindFlags,
    pub current: *mut cmd_find_state,
    pub s: *mut session,
    pub wl: *mut winlink,
    pub w: *mut window,
    pub wp: *mut window_pane,
    pub idx: ::core::ffi::c_int,
}

impl Default for cmd_find_state {
    /// Nothing found and no flags: the all-zero state a calloc'ed or
    /// `memset` C structure started with. `idx` is 0 here, not the -1 that
    /// [`cmd_find_clear_state`] uses for "no index".
    fn default() -> Self {
        cmd_find_state {
            flags: FindFlags::empty(),
            current: ::core::ptr::null_mut(),
            s: ::core::ptr::null_mut(),
            wl: ::core::ptr::null_mut(),
            w: ::core::ptr::null_mut(),
            wp: ::core::ptr::null_mut(),
            idx: 0,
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
    session: Option<CString>,
    window: Option<CString>,
    pane: Option<CString>,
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
    fn parse(target: &CStr, kind: TargetKind) -> Self {
        let target = target.to_bytes();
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
fn target_part(name: &[u8], aliases: &[(&[u8], &[u8])]) -> Option<CString> {
    if name.is_empty() {
        return None;
    }
    let name = aliases
        .iter()
        .find(|(long, _)| *long == name)
        .map_or(name, |(_, short)| *short);
    Some(CString::new(name).expect("a part of a C string has no NUL"))
}

/// The count after a leading `+` or `-` in a relative target: 1 when there
/// is none, `None` when it is not a number from 1 to `INT_MAX`.
fn relative_count(digits: &[u8]) -> Option<::core::ffi::c_int> {
    if digits.is_empty() {
        return Some(1);
    }
    let count = strtonum_bytes(digits, 1, INT_MAX.into()).ok()?;
    // Bounded by `INT_MAX` just above.
    Some(count as ::core::ffi::c_int)
}

/// An index from 0 to `INT_MAX`, or `None` when `name` is not one.
fn target_index(name: &[u8]) -> Option<::core::ffi::c_int> {
    let index = strtonum_bytes(name, 0, INT_MAX.into()).ok()?;
    // Bounded by `INT_MAX` just above.
    Some(index as ::core::ffi::c_int)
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
unsafe fn cmd_find_inside_pane(client: *mut client) -> *mut window_pane {
    if client.is_null() {
        return ::core::ptr::null_mut();
    }
    let mut pane = window_pane_tree_first();
    while !pane.is_null() {
        if (*pane).fd != -1
            && CStr::from_ptr(
                (*pane)
                    .tty
                    .as_ptr(),
            ) == CStr::from_ptr((*client).ttyname)
        {
            break;
        }
        pane = window_pane_tree_next(pane);
    }
    if pane.is_null()
        && let Some(entry) = environment::find_entry((*client).environ, c"TMUX_PANE".as_ptr())
    {
        let value = match entry.value() {
            EnvironmentValue::Cleared => ::core::ptr::null(),
            EnvironmentValue::Value(value) => value.as_ptr(),
        };
        pane = window_pane_find_by_id_str(value);
    }
    if !pane.is_null() {
        crate::log_debug!(
            "cmd_find_inside_pane: got pane %{} ({})",
            (*pane)
                .id
                .get(),
            LogBytes::c_str(
                (*pane)
                    .tty
                    .as_ptr()
            ),
        );
    }
    pane
}

/// Whether `client` was active more recently than `than`; any client beats none.
unsafe fn cmd_find_client_better(client: *mut client, than: *mut client) -> bool {
    if than.is_null() {
        return true;
    }
    let (active, other) = (&(*client).activity_time, &(*than).activity_time);
    (active.tv_sec, active.tv_usec) > (other.tv_sec, other.tv_usec)
}

/// The most recently active client attached to `s`, or to any session when
/// nothing is attached to `s`.
pub unsafe fn cmd_find_best_client(mut s: *mut session) -> *mut client {
    if (*s).attached == 0 {
        s = ::core::ptr::null_mut();
    }
    let mut best = ::core::ptr::null_mut();
    let mut candidate = clients.tqh_first;
    while !candidate.is_null() {
        let attached_to = (*candidate).session;
        if !attached_to.is_null() && (s.is_null() || attached_to == s) && cmd_find_client_better(candidate, best)
        {
            best = candidate;
        }
        candidate = (*candidate)
            .entry
            .tqe_next;
    }
    best
}

/// Whether `s` is a better pick than `than`: unattached first when `flags`
/// prefer it, then the more recently active; any session beats none.
unsafe fn cmd_find_session_better(s: *mut session, than: *mut session, flags: FindFlags) -> bool {
    if than.is_null() {
        return true;
    }
    if flags.contains(FindFlags::PREFER_UNATTACHED) {
        let than_attached = (*than).attached != 0;
        let attached = (*s).attached != 0;
        if than_attached && !attached {
            return true;
        } else if !than_attached && attached {
            return false;
        }
    }
    let (active, other) = (&(*s).activity_time, &(*than).activity_time);
    (active.tv_sec, active.tv_usec) > (other.tv_sec, other.tv_usec)
}

/// Whether `s` is alive and has a current window with an active pane.
unsafe fn cmd_find_session_valid(s: *mut session) -> bool {
    session_alive(s) != 0
        && !(*s)
            .curw
            .is_null()
        && !(*(*s).curw)
            .window
            .is_null()
        && !(*(*(*s).curw).window)
            .active
            .is_null()
}

/// The best valid session among `candidates`, or among all sessions when
/// there is no list to choose from.
unsafe fn cmd_find_best_session(candidates: Option<&[*mut session]>, flags: FindFlags) -> *mut session {
    crate::log_debug!("cmd_find_best_session: {} sessions to try", candidates.map_or(0, <[_]>::len),);
    let mut best = ::core::ptr::null_mut();
    let mut consider = |s: *mut session| {
        if cmd_find_session_valid(s) && cmd_find_session_better(s, best, flags) {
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

/// Points `fs` at the best session holding `fs.w`, and at its winlink.
unsafe fn cmd_find_best_session_with_window(fs: *mut cmd_find_state) -> bool {
    crate::log_debug!(
        "cmd_find_best_session_with_window: window is @{}",
        (*(*fs).w)
            .id
            .get(),
    );
    let mut holding = Vec::new();
    let mut s = sessions_first();
    while !s.is_null() {
        if session_has(s, (*fs).w) != 0 {
            holding.push(s);
        }
        s = sessions_next(s);
    }
    if holding.is_empty() {
        return false;
    }
    (*fs).s = cmd_find_best_session(Some(&holding), (*fs).flags);
    !(*fs)
        .s
        .is_null()
        && cmd_find_best_winlink_with_window(fs)
}

/// Points `fs` at the winlink of `fs.s` showing `fs.w`, preferring the
/// current one.
unsafe fn cmd_find_best_winlink_with_window(fs: *mut cmd_find_state) -> bool {
    crate::log_debug!(
        "cmd_find_best_winlink_with_window: window is @{}",
        (*(*fs).w)
            .id
            .get(),
    );
    let s = (*fs).s;
    let mut found = ::core::ptr::null_mut();
    if !(*s)
        .curw
        .is_null()
        && (*(*s).curw).window == (*fs).w
    {
        found = (*s).curw;
    } else {
        let mut wl = winlinks_first(&raw mut (*s).windows);
        while !wl.is_null() {
            if (*wl).window == (*fs).w {
                found = wl;
                break;
            }
            wl = winlinks_next(wl);
        }
    }
    if found.is_null() {
        return false;
    }
    (*fs).wl = found;
    (*fs).idx = (*found).idx;
    true
}

/// Takes the window and index from `fs.wl`.
unsafe fn cmd_find_use_winlink(fs: *mut cmd_find_state) {
    (*fs).idx = (*(*fs).wl).idx;
    (*fs).w = (*(*fs).wl).window;
}

/// Points `fs.s` at the one session whose name `matches`; none or several
/// leave it alone.
unsafe fn cmd_find_match_session(fs: *mut cmd_find_state, matches: impl Fn(&CStr) -> bool) -> NameMatch {
    let mut found: *mut session = ::core::ptr::null_mut();
    let mut s = sessions_first();
    while !s.is_null() {
        if matches(CStr::from_ptr((*s).name)) {
            if !found.is_null() {
                return NameMatch::Ambiguous;
            }
            found = s;
        }
        s = sessions_next(s);
    }
    if found.is_null() {
        return NameMatch::Unmatched;
    }
    (*fs).s = found;
    NameMatch::Unique
}

/// Points `fs` at the one winlink of `fs.s` whose window name `matches`.
/// Several matches leave `fs.wl` at the first and none leave it null, as
/// tmux did.
unsafe fn cmd_find_match_winlink(fs: *mut cmd_find_state, matches: impl Fn(&CStr) -> bool) -> NameMatch {
    (*fs).wl = ::core::ptr::null_mut();
    let mut wl = winlinks_first(&raw mut (*(*fs).s).windows);
    while !wl.is_null() {
        if matches(CStr::from_ptr((*(*wl).window).name)) {
            if !(*fs)
                .wl
                .is_null()
            {
                return NameMatch::Ambiguous;
            }
            (*fs).wl = wl;
        }
        wl = winlinks_next(wl);
    }
    if (*fs)
        .wl
        .is_null()
    {
        return NameMatch::Unmatched;
    }
    cmd_find_use_winlink(fs);
    NameMatch::Unique
}

/// Whether `pattern` matches `name` as an `fnmatch(3)` pattern.
unsafe fn cmd_find_pattern_matches(pattern: &CStr, name: &CStr) -> bool {
    fnmatch(pattern.as_ptr(), name.as_ptr(), 0) == 0
}

/// Finds the session `name` names: by id, full name, client, then the one
/// session it is a prefix of or matches as a pattern.
unsafe fn cmd_find_get_session(fs: *mut cmd_find_state, name: &CStr) -> bool {
    crate::log_debug!("cmd_find_get_session: {}", LogBytes(name.to_bytes()));
    if name
        .to_bytes()
        .starts_with(b"$")
    {
        (*fs).s = session_find_by_id_str(name.as_ptr());
        return !(*fs)
            .s
            .is_null();
    }
    (*fs).s = session_find(name.as_ptr());
    if !(*fs)
        .s
        .is_null()
    {
        return true;
    }
    let client = cmd_find_client(::core::ptr::null_mut(), name.as_ptr(), true);
    if !client.is_null()
        && !(*client)
            .session
            .is_null()
    {
        (*fs).s = (*client).session;
        return true;
    }
    if (*fs)
        .flags
        .contains(FindFlags::EXACT_SESSION)
    {
        return false;
    }
    match cmd_find_match_session(fs, |candidate| {
        candidate
            .to_bytes()
            .starts_with(name.to_bytes())
    }) {
        NameMatch::Unique => return true,
        NameMatch::Ambiguous => return false,
        NameMatch::Unmatched => {}
    }
    cmd_find_match_session(fs, |candidate| cmd_find_pattern_matches(name, candidate)) == NameMatch::Unique
}

/// Finds the window `name` names: by id, in the current session, or (unless
/// `only`) as a session meaning its current window.
unsafe fn cmd_find_get_window(fs: *mut cmd_find_state, name: &CStr, only: bool) -> bool {
    crate::log_debug!("cmd_find_get_window: {}", LogBytes(name.to_bytes()));
    if name
        .to_bytes()
        .starts_with(b"@")
    {
        (*fs).w = window_find_by_id_str(name.as_ptr());
        return !(*fs)
            .w
            .is_null()
            && cmd_find_best_session_with_window(fs);
    }
    (*fs).s = (*(*fs).current).s;
    if cmd_find_get_window_with_session(fs, name) {
        return true;
    }
    if !only && cmd_find_get_session(fs, name) {
        (*fs).wl = (*(*fs).s).curw;
        (*fs).w = (*(*fs).wl).window;
        if !(*fs)
            .flags
            .contains(FindFlags::WINDOW_INDEX)
        {
            (*fs).idx = (*(*fs).wl).idx;
        }
        return true;
    }
    false
}

/// Finds the window `name` names in `fs.s`: by id, relative (`+n`, `-n`),
/// special (`!`, `^`, `$`), index, then exact name, the one prefix and the
/// one pattern match. `=` (exact) skips the relative, special and inexact
/// forms.
unsafe fn cmd_find_get_window_with_session(fs: *mut cmd_find_state, name: &CStr) -> bool {
    crate::log_debug!("cmd_find_get_window_with_session: {}", LogBytes(name.to_bytes()),);
    let text = name.to_bytes();
    let exact = (*fs)
        .flags
        .contains(FindFlags::EXACT_WINDOW);
    let s = (*fs).s;
    (*fs).wl = (*s).curw;
    (*fs).w = (*(*fs).wl).window;

    if text.starts_with(b"@") {
        (*fs).w = window_find_by_id_str(name.as_ptr());
        if (*fs)
            .w
            .is_null()
            || session_has(s, (*fs).w) == 0
        {
            return false;
        }
        return cmd_find_best_winlink_with_window(fs);
    }

    if !exact
        && let Some((&sign, digits)) = text.split_first()
        && (sign == b'+' || sign == b'-')
    {
        let Some(count) = relative_count(digits) else {
            return false;
        };
        let current = (*(*s).curw).idx;
        if (*fs)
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
            (*fs).idx = index;
            return true;
        }
        (*fs).wl = if sign == b'+' {
            winlink_next_by_number((*s).curw, s, count)
        } else {
            winlink_previous_by_number((*s).curw, s, count)
        };
        if !(*fs)
            .wl
            .is_null()
        {
            cmd_find_use_winlink(fs);
            return true;
        }
    }

    if !exact {
        let special = match text {
            b"!" => Some(
                (*s).lastw
                    .tqh_first,
            ),
            b"^" => Some(winlinks_first(&raw mut (*s).windows)),
            b"$" => Some(winlinks_last(&raw mut (*s).windows)),
            _ => None,
        };
        if let Some(wl) = special {
            (*fs).wl = wl;
            if wl.is_null() {
                return false;
            }
            cmd_find_use_winlink(fs);
            return true;
        }
    }

    if !text.starts_with(b"+")
        && !text.starts_with(b"-")
        && let Some(index) = target_index(text)
    {
        (*fs).wl = winlink_find_by_index(&raw mut (*s).windows, index);
        if !(*fs)
            .wl
            .is_null()
        {
            cmd_find_use_winlink(fs);
            return true;
        }
        if (*fs)
            .flags
            .contains(FindFlags::WINDOW_INDEX)
        {
            (*fs).idx = index;
            return true;
        }
    }

    match cmd_find_match_winlink(fs, |window_name| window_name == name) {
        NameMatch::Unique => return true,
        NameMatch::Ambiguous => return false,
        NameMatch::Unmatched if exact => return false,
        NameMatch::Unmatched => {}
    }
    match cmd_find_match_winlink(fs, |window_name| {
        window_name
            .to_bytes()
            .starts_with(text)
    }) {
        NameMatch::Unique => return true,
        NameMatch::Ambiguous => return false,
        NameMatch::Unmatched => {}
    }
    cmd_find_match_winlink(fs, |window_name| cmd_find_pattern_matches(name, window_name)) == NameMatch::Unique
}

/// Finds the pane `name` names: by id, in the current window, or (unless
/// `only`) as a window meaning its active pane.
unsafe fn cmd_find_get_pane(fs: *mut cmd_find_state, name: &CStr, only: bool) -> bool {
    crate::log_debug!("cmd_find_get_pane: {}", LogBytes(name.to_bytes()));
    if name
        .to_bytes()
        .starts_with(b"%")
    {
        (*fs).wp = window_pane_find_by_id_str(name.as_ptr());
        if (*fs)
            .wp
            .is_null()
        {
            return false;
        }
        (*fs).w = (*(*fs).wp).window;
        return cmd_find_best_session_with_window(fs);
    }
    let current = (*fs).current;
    (*fs).s = (*current).s;
    (*fs).wl = (*current).wl;
    (*fs).idx = (*current).idx;
    (*fs).w = (*current).w;
    if cmd_find_get_pane_with_window(fs, name) {
        return true;
    }
    if !only && cmd_find_get_window(fs, name, false) {
        (*fs).wp = (*(*fs).w).active;
        return true;
    }
    false
}

/// Finds the pane `name` names in the current window of `fs.s`, or by id in
/// any of its windows.
unsafe fn cmd_find_get_pane_with_session(fs: *mut cmd_find_state, name: &CStr) -> bool {
    crate::log_debug!("cmd_find_get_pane_with_session: {}", LogBytes(name.to_bytes()),);
    if name
        .to_bytes()
        .starts_with(b"%")
    {
        (*fs).wp = window_pane_find_by_id_str(name.as_ptr());
        if (*fs)
            .wp
            .is_null()
        {
            return false;
        }
        (*fs).w = (*(*fs).wp).window;
        return cmd_find_best_winlink_with_window(fs);
    }
    (*fs).wl = (*(*fs).s).curw;
    cmd_find_use_winlink(fs);
    cmd_find_get_pane_with_window(fs, name)
}

/// Finds the pane `name` names in `fs.w`: by id, special (`!`, `{up-of}`,
/// ...), relative (`+n`, `-n`), index, then as a pane name.
unsafe fn cmd_find_get_pane_with_window(fs: *mut cmd_find_state, name: &CStr) -> bool {
    crate::log_debug!("cmd_find_get_pane_with_window: {}", LogBytes(name.to_bytes()),);
    let text = name.to_bytes();
    let window = (*fs).w;

    if text.starts_with(b"%") {
        (*fs).wp = window_pane_find_by_id_str(name.as_ptr());
        return !(*fs)
            .wp
            .is_null()
            && (*(*fs).wp).window == window;
    }

    let special = match text {
        b"!" => Some(
            (*window)
                .last_panes
                .tqh_first,
        ),
        b"{up-of}" => Some(window_pane_find_up((*window).active)),
        b"{down-of}" => Some(window_pane_find_down((*window).active)),
        b"{left-of}" => Some(window_pane_find_left((*window).active)),
        b"{right-of}" => Some(window_pane_find_right((*window).active)),
        _ => None,
    };
    if let Some(pane) = special {
        (*fs).wp = pane;
        return !pane.is_null();
    }

    if let Some((&sign, digits)) = text.split_first()
        && (sign == b'+' || sign == b'-')
    {
        let Some(count) = relative_count(digits) else {
            return false;
        };
        // From 1 to `INT_MAX`, so it fits the unsigned count as it is.
        let count = count as u_int;
        let active = (*window).active;
        (*fs).wp = if sign == b'+' {
            window_pane_next_by_number(window, active, count)
        } else {
            window_pane_previous_by_number(window, active, count)
        };
        if !(*fs)
            .wp
            .is_null()
        {
            return true;
        }
    }

    if let Some(index) = target_index(text) {
        // From 0 to `INT_MAX`, so it fits the unsigned index as it is.
        (*fs).wp = window_pane_at_index(window, index as u_int);
        if !(*fs)
            .wp
            .is_null()
        {
            return true;
        }
    }

    (*fs).wp = window_find_string(window, name.as_ptr());
    !(*fs)
        .wp
        .is_null()
}

pub unsafe fn cmd_find_clear_state(fs: *mut cmd_find_state, flags: FindFlags) {
    *fs = cmd_find_state {
        flags,
        idx: -1,
        ..cmd_find_state::default()
    };
}
pub unsafe fn cmd_find_empty_state(fs: *mut cmd_find_state) -> ::core::ffi::c_int {
    ((*fs)
        .s
        .is_null()
        && (*fs)
            .wl
            .is_null()
        && (*fs)
            .w
            .is_null()
        && (*fs)
            .wp
            .is_null()) as ::core::ffi::c_int
}
pub unsafe fn cmd_find_valid_state(fs: *mut cmd_find_state) -> ::core::ffi::c_int {
    if (*fs)
        .s
        .is_null()
        || (*fs)
            .wl
            .is_null()
        || (*fs)
            .w
            .is_null()
        || (*fs)
            .wp
            .is_null()
    {
        return 0;
    }
    if session_alive((*fs).s) == 0 {
        return 0;
    }
    let mut wl = winlinks_first(&raw mut (*(*fs).s).windows);
    while !wl.is_null() {
        if (*wl).window == (*fs).w && wl == (*fs).wl {
            break;
        }
        wl = winlinks_next(wl);
    }
    if wl.is_null() {
        return 0;
    }
    if (*fs).w != (*(*fs).wl).window {
        return 0;
    }
    window_has_pane((*fs).w, (*fs).wp)
}
pub unsafe fn cmd_find_copy_state(dst: *mut cmd_find_state, src: *mut cmd_find_state) {
    (*dst).s = (*src).s;
    (*dst).wl = (*src).wl;
    (*dst).idx = (*src).idx;
    (*dst).w = (*src).w;
    (*dst).wp = (*src).wp;
}
/// Logs what `fs` points at, one line per part, under `prefix`.
unsafe fn cmd_find_log_state(prefix: &str, fs: *mut cmd_find_state) {
    let s = (*fs).s;
    if s.is_null() {
        crate::log_debug!("{prefix}: s=none");
    } else {
        crate::log_debug!(
            "{prefix}: s=${} {}",
            (*s).id
                .get(),
            LogBytes::c_str((*s).name),
        );
    }
    let wl = (*fs).wl;
    if wl.is_null() {
        crate::log_debug!("{prefix}: wl=none");
    } else {
        // C printed the index with `%u`, so a negative one shows its
        // unsigned bits.
        crate::log_debug!(
            "{prefix}: wl={} {} w=@{} {}",
            (*wl).idx as u32,
            ((*wl).window == (*fs).w) as ::core::ffi::c_int,
            (*(*fs).w)
                .id
                .get(),
            LogBytes::c_str((*(*fs).w).name),
        );
    }
    let wp = (*fs).wp;
    if wp.is_null() {
        crate::log_debug!("{prefix}: wp=none");
    } else {
        crate::log_debug!(
            "{prefix}: wp=%{}",
            (*wp)
                .id
                .get()
        );
    }
    if (*fs).idx == -1 {
        crate::log_debug!("{prefix}: idx=none");
    } else {
        crate::log_debug!("{prefix}: idx={}", (*fs).idx);
    }
}
pub unsafe fn cmd_find_from_session(fs: *mut cmd_find_state, s: *mut session, flags: FindFlags) {
    cmd_find_clear_state(fs, flags);
    (*fs).s = s;
    (*fs).wl = (*(*fs).s).curw;
    (*fs).w = (*(*fs).wl).window;
    (*fs).wp = (*(*fs).w).active;
    cmd_find_log_state("cmd_find_from_session", fs);
}
pub unsafe fn cmd_find_from_winlink(fs: *mut cmd_find_state, wl: *mut winlink, flags: FindFlags) {
    cmd_find_clear_state(fs, flags);
    (*fs).s = (*wl).session as *mut session;
    (*fs).wl = wl;
    (*fs).w = (*wl).window;
    (*fs).wp = (*(*wl).window).active;
    cmd_find_log_state("cmd_find_from_winlink", fs);
}
pub unsafe fn cmd_find_from_session_window(
    fs: *mut cmd_find_state,
    s: *mut session,
    w: *mut window,
    flags: FindFlags,
) -> ::core::ffi::c_int {
    cmd_find_clear_state(fs, flags);
    (*fs).s = s;
    (*fs).w = w;
    if !cmd_find_best_winlink_with_window(fs) {
        cmd_find_clear_state(fs, flags);
        return -1;
    }
    (*fs).wp = (*(*fs).w).active;
    cmd_find_log_state("cmd_find_from_session_window", fs);
    0
}
pub unsafe fn cmd_find_from_window(
    fs: *mut cmd_find_state,
    w: *mut window,
    flags: FindFlags,
) -> ::core::ffi::c_int {
    cmd_find_clear_state(fs, flags);
    (*fs).w = w;
    if !cmd_find_best_session_with_window(fs) {
        cmd_find_clear_state(fs, flags);
        return -1;
    }
    if !cmd_find_best_winlink_with_window(fs) {
        cmd_find_clear_state(fs, flags);
        return -1;
    }
    (*fs).wp = (*(*fs).w).active;
    cmd_find_log_state("cmd_find_from_window", fs);
    0
}
pub unsafe fn cmd_find_from_winlink_pane(
    fs: *mut cmd_find_state,
    wl: *mut winlink,
    wp: *mut window_pane,
    flags: FindFlags,
) {
    cmd_find_clear_state(fs, flags);
    (*fs).s = (*wl).session as *mut session;
    (*fs).wl = wl;
    (*fs).idx = (*(*fs).wl).idx;
    (*fs).w = (*(*fs).wl).window;
    (*fs).wp = wp;
    cmd_find_log_state("cmd_find_from_winlink_pane", fs);
}
pub unsafe fn cmd_find_from_pane(
    fs: *mut cmd_find_state,
    wp: *mut window_pane,
    flags: FindFlags,
) -> ::core::ffi::c_int {
    if cmd_find_from_window(fs, (*wp).window, flags) != 0 {
        return -1;
    }
    (*fs).wp = wp;
    cmd_find_log_state("cmd_find_from_pane", fs);
    0
}
pub unsafe fn cmd_find_from_nothing(fs: *mut cmd_find_state, flags: FindFlags) -> ::core::ffi::c_int {
    cmd_find_clear_state(fs, flags);
    (*fs).s = cmd_find_best_session(None, flags);
    if (*fs)
        .s
        .is_null()
    {
        cmd_find_clear_state(fs, flags);
        return -1;
    }
    (*fs).wl = (*(*fs).s).curw;
    (*fs).idx = (*(*fs).wl).idx;
    (*fs).w = (*(*fs).wl).window;
    (*fs).wp = (*(*fs).w).active;
    cmd_find_log_state("cmd_find_from_nothing", fs);
    0
}
pub unsafe fn cmd_find_from_mouse(
    fs: *mut cmd_find_state,
    m: *mut MouseEvent,
    flags: FindFlags,
) -> ::core::ffi::c_int {
    cmd_find_clear_state(fs, flags);
    if !(*m).valid {
        return -1;
    }
    (*fs).wp = cmd_mouse_pane(m, &raw mut (*fs).s, &raw mut (*fs).wl);
    if (*fs)
        .wp
        .is_null()
    {
        cmd_find_clear_state(fs, flags);
        return -1;
    }
    (*fs).w = (*(*fs).wl).window;
    cmd_find_log_state("cmd_find_from_mouse", fs);
    0
}
pub unsafe fn cmd_find_from_client(
    fs: *mut cmd_find_state,
    c: *mut client,
    flags: FindFlags,
) -> ::core::ffi::c_int {
    if c.is_null() {
        return cmd_find_from_nothing(fs, flags);
    }
    if !(*c)
        .session
        .is_null()
    {
        cmd_find_clear_state(fs, flags);
        (*fs).wp = (*(*(*(*c).session).curw).window).active;
        if (*fs)
            .wp
            .is_null()
        {
            cmd_find_from_session(fs, (*c).session, flags);
            return 0;
        }
        (*fs).s = (*c).session;
        (*fs).wl = (*(*fs).s).curw;
        (*fs).w = (*(*fs).wl).window;
        cmd_find_log_state("cmd_find_from_client", fs);
        return 0;
    }
    cmd_find_clear_state(fs, flags);
    let wp = cmd_find_inside_pane(c);
    if !wp.is_null() {
        (*fs).w = (*wp).window;
        if cmd_find_best_session_with_window(fs) {
            (*fs).wl = (*(*fs).s).curw;
            (*fs).w = (*(*fs).wl).window;
            (*fs).wp = (*(*fs).w).active;
            cmd_find_log_state("cmd_find_from_client", fs);
            return 0;
        }
    }
    cmd_find_from_nothing(fs, flags)
}

/// Resolves `target` (the current state when null or empty) into `fs` as a
/// `kind`: 0 when found, -1 after reporting why not. [`FindFlags::CAN_FAIL`]
/// returns 0 either way.
pub unsafe fn cmd_find_target(
    fs: *mut cmd_find_state,
    item: *mut cmdq_item,
    target: *const ::core::ffi::c_char,
    kind: TargetKind,
    mut flags: FindFlags,
) -> ::core::ffi::c_int {
    if flags.contains(FindFlags::CAN_FAIL) {
        flags |= FindFlags::QUIET;
    }
    let target = (!target.is_null()).then(|| CStr::from_ptr(target));
    crate::log_debug!(
        "cmd_find_target: target {}, type {}, item {}, flags {}",
        LogBytes(target.map_or(b"none", CStr::to_bytes)),
        match kind {
            TargetKind::Pane => "pane",
            TargetKind::Window => "window",
            TargetKind::Session => "session",
        },
        CPointer(item),
        find_flag_names(flags),
    );
    cmd_find_clear_state(fs, flags);

    // `fs.current` may point at this until the lookup is done.
    let mut client_current = cmd_find_state::default();
    let resolved = match cmd_find_pick_current(item, flags, &raw mut client_current) {
        Some(current) => {
            (*fs).current = current;
            if cmd_find_valid_state(current) == 0 {
                crate::fatalx!("invalid current find state");
            }
            cmd_find_resolve(fs, item, target.unwrap_or_default(), kind, flags)
        }
        None => Err(TargetNotFound),
    };
    (*fs).current = ::core::ptr::null_mut();

    match resolved {
        Ok(()) => {
            cmd_find_log_state("cmd_find_target", fs);
            0
        }
        Err(TargetNotFound) => {
            crate::log_debug!("cmd_find_target: error");
            if flags.contains(FindFlags::CAN_FAIL) { 0 } else { -1 }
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
    item: *mut cmdq_item,
    flags: FindFlags,
    from_client: *mut cmd_find_state,
) -> Option<*mut cmd_find_state> {
    if server_check_marked() != 0 && flags.contains(FindFlags::DEFAULT_MARKED) {
        crate::log_debug!("cmd_find_target: current is marked pane");
        return Some(&raw mut marked_pane);
    }
    if cmd_find_valid_state(cmdq_get_current(item)) != 0 {
        crate::log_debug!("cmd_find_target: current is from queue");
        return Some(cmdq_get_current(item));
    }
    if cmd_find_from_client(from_client, cmdq_get_client(item), flags) == 0 {
        crate::log_debug!("cmd_find_target: current is from client");
        return Some(from_client);
    }
    cmd_find_report(item, flags, |message| message.bytes(b"no current target"));
    None
}

/// Reports a failed lookup, unless `flags` ask for quiet.
unsafe fn cmd_find_report(
    item: *mut cmdq_item,
    flags: FindFlags,
    build: impl FnOnce(&mut ByteWriter),
) -> TargetNotFound {
    if !flags.contains(FindFlags::QUIET) {
        cmdq_error_fmt(item, build);
    }
    TargetNotFound
}

/// Resolves `target` into `fs`, relative to `fs.current`: the current state
/// itself, the client's (`@`), the mouse's (`=`), the marked pane (`~`), or
/// the parts the target names.
unsafe fn cmd_find_resolve(
    fs: *mut cmd_find_state,
    item: *mut cmdq_item,
    target: &CStr,
    kind: TargetKind,
    flags: FindFlags,
) -> Result<(), TargetNotFound> {
    match target.to_bytes() {
        b"" => {
            cmd_find_use_current(fs, flags);
            Ok(())
        }
        b"@" | b"{active}" | b"{current}" => {
            let c = cmdq_get_client(item);
            if c.is_null()
                || (*c)
                    .session
                    .is_null()
            {
                // Reported even when quiet.
                cmdq_error_fmt(item, |message| message.bytes(b"no current client"));
                return Err(TargetNotFound);
            }
            (*fs).wl = (*(*c).session).curw;
            (*fs).wp = (*(*(*(*c).session).curw).window).active;
            (*fs).w = (*(*(*c).session).curw).window;
            Ok(())
        }
        b"=" | b"{mouse}" => cmd_find_from_mouse_target(fs, item, kind, flags),
        b"~" | b"{marked}" => {
            if server_check_marked() == 0 {
                return Err(cmd_find_report(item, flags, |message| message.bytes(b"no marked target")));
            }
            cmd_find_copy_state(fs, &raw mut marked_pane);
            Ok(())
        }
        _ => cmd_find_resolve_parts(fs, item, target, kind, flags),
    }
}

/// Copies the current state; a window index target leaves the index unset.
unsafe fn cmd_find_use_current(fs: *mut cmd_find_state, flags: FindFlags) {
    cmd_find_copy_state(fs, (*fs).current);
    if flags.contains(FindFlags::WINDOW_INDEX) {
        (*fs).idx = -1;
    }
}

/// Resolves the mouse target: the pane under the mouse for a pane target,
/// otherwise its window (or its session's current one) and active pane.
unsafe fn cmd_find_from_mouse_target(
    fs: *mut cmd_find_state,
    item: *mut cmdq_item,
    kind: TargetKind,
    flags: FindFlags,
) -> Result<(), TargetNotFound> {
    let m = &raw mut (*cmdq_get_event(item)).m;
    if kind == TargetKind::Pane {
        (*fs).wp = cmd_mouse_pane(m, &raw mut (*fs).s, &raw mut (*fs).wl);
        if !(*fs)
            .wp
            .is_null()
        {
            (*fs).w = (*(*fs).wl).window;
            return Ok(());
        }
    }
    (*fs).wl = cmd_mouse_window(m, &raw mut (*fs).s);
    if (*fs)
        .wl
        .is_null()
        && !(*fs)
            .s
            .is_null()
    {
        (*fs).wl = (*(*fs).s).curw;
    }
    if !(*fs)
        .wl
        .is_null()
    {
        (*fs).w = (*(*fs).wl).window;
        (*fs).wp = (*(*fs).w).active;
    }
    if (*fs)
        .wp
        .is_null()
    {
        return Err(cmd_find_report(item, flags, |message| message.bytes(b"no mouse target")));
    }
    Ok(())
}

/// Where looking up the parts of a target ended.
enum PartsLookup<'a> {
    Found,
    /// The target named no part, so it means the current state.
    Current,
    MissingWindow(&'a CStr),
    MissingPane(&'a CStr),
}

/// Resolves a `session:window.pane` target (see [`TargetSpec::parse`]).
unsafe fn cmd_find_resolve_parts(
    fs: *mut cmd_find_state,
    item: *mut cmdq_item,
    target: &CStr,
    kind: TargetKind,
    flags: FindFlags,
) -> Result<(), TargetNotFound> {
    // Step 1: split the target.
    let spec = TargetSpec::parse(target, kind);
    if spec.exact_session {
        (*fs).flags |= FindFlags::EXACT_SESSION;
    }
    if spec.exact_window {
        (*fs).flags |= FindFlags::EXACT_WINDOW;
    }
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
            named.extend_from_slice(name.to_bytes());
        }
    }
    if !named.is_empty() {
        crate::log_debug!("cmd_find_target: target {} is {}", LogBytes(target.to_bytes()), LogBytes(&named),);
    }
    if pane.is_some() && flags.contains(FindFlags::WINDOW_INDEX) {
        return Err(cmd_find_report(item, flags, |message| message.bytes(b"can't specify pane here")));
    }

    // Step 2: a session first, then a window and pane inside it; without a
    // session, a window or pane may fall back as the spec allows.
    if let Some(session) = session
        && !cmd_find_get_session(fs, session)
    {
        return Err(cmd_find_report(item, flags, |message| {
            message.bytes(b"can't find session: ");
            message.bytes(session.to_bytes());
        }));
    }
    let lookup = match (session, window, pane) {
        (Some(_), None, None) => {
            (*fs).wl = (*(*fs).s).curw;
            (*fs).idx = -1;
            (*fs).w = (*(*fs).wl).window;
            (*fs).wp = (*(*fs).w).active;
            PartsLookup::Found
        }
        (Some(_), Some(window), None) => {
            if cmd_find_get_window_with_session(fs, window) {
                cmd_find_use_active_pane(fs);
                PartsLookup::Found
            } else {
                PartsLookup::MissingWindow(window)
            }
        }
        (Some(_), None, Some(pane)) => {
            if cmd_find_get_pane_with_session(fs, pane) {
                PartsLookup::Found
            } else {
                PartsLookup::MissingPane(pane)
            }
        }
        (Some(_), Some(window), Some(pane)) => {
            if !cmd_find_get_window_with_session(fs, window) {
                PartsLookup::MissingWindow(window)
            } else if cmd_find_get_pane_with_window(fs, pane) {
                PartsLookup::Found
            } else {
                PartsLookup::MissingPane(pane)
            }
        }
        (None, Some(window), Some(pane)) => {
            if !cmd_find_get_window(fs, window, spec.window_only) {
                PartsLookup::MissingWindow(window)
            } else if cmd_find_get_pane_with_window(fs, pane) {
                PartsLookup::Found
            } else {
                PartsLookup::MissingPane(pane)
            }
        }
        (None, Some(window), None) => {
            if cmd_find_get_window(fs, window, spec.window_only) {
                cmd_find_use_active_pane(fs);
                PartsLookup::Found
            } else {
                PartsLookup::MissingWindow(window)
            }
        }
        (None, None, Some(pane)) => {
            if cmd_find_get_pane(fs, pane, spec.pane_only) {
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
            cmd_find_use_current(fs, flags);
            Ok(())
        }
        PartsLookup::MissingWindow(name) => Err(cmd_find_report(item, flags, |message| {
            message.bytes(b"can't find window: ");
            message.bytes(name.to_bytes());
        })),
        PartsLookup::MissingPane(name) => Err(cmd_find_report(item, flags, |message| {
            message.bytes(b"can't find pane: ");
            message.bytes(name.to_bytes());
        })),
    }
}

/// Takes the active pane of the window `fs.wl` shows, when there is one; a
/// window index that does not exist yet has none.
unsafe fn cmd_find_use_active_pane(fs: *mut cmd_find_state) {
    if !(*fs)
        .wl
        .is_null()
    {
        (*fs).wp = (*(*(*fs).wl).window).active;
    }
}

/// The client to use when none is named: the item's own when it is attached,
/// else the best client for the session holding the pane it runs in, or for
/// the best session.
unsafe fn cmd_find_current_client(item: *mut cmdq_item, quiet: bool) -> *mut client {
    let c = if item.is_null() {
        ::core::ptr::null_mut()
    } else {
        cmdq_get_client(item)
    };
    if !c.is_null()
        && !(*c)
            .session
            .is_null()
    {
        return c;
    }
    let mut found = ::core::ptr::null_mut();
    let inside = cmd_find_inside_pane(c);
    if !inside.is_null() {
        let mut fs = cmd_find_state::default();
        cmd_find_clear_state(&raw mut fs, FindFlags::QUIET);
        fs.w = (*inside).window;
        if cmd_find_best_session_with_window(&raw mut fs) {
            found = cmd_find_best_client(fs.s);
        }
    } else {
        let s = cmd_find_best_session(None, FindFlags::QUIET);
        if !s.is_null() {
            found = cmd_find_best_client(s);
        }
    }
    if found.is_null() && !item.is_null() && !quiet {
        cmdq_error_fmt(item, |message| message.bytes(b"no current client"));
    }
    crate::log_debug!("cmd_find_current_client: no target, return {}", CPointer(found),);
    found
}
/// The attached client `target` names (see [`client_target_matches`]), or
/// the current one when `target` is null. Unless `quiet`, a miss is reported.
pub unsafe fn cmd_find_client(
    item: *mut cmdq_item,
    target: *const ::core::ffi::c_char,
    quiet: bool,
) -> *mut client {
    if target.is_null() {
        return cmd_find_current_client(item, quiet);
    }
    let name = client_target_name(CStr::from_ptr(target).to_bytes());
    let mut c = clients.tqh_first;
    while !c.is_null() {
        if !(*c)
            .session
            .is_null()
            && client_target_matches(
                name,
                CStr::from_ptr((*c).name).to_bytes(),
                CStr::from_ptr((*c).ttyname).to_bytes(),
            )
        {
            break;
        }
        c = (*c)
            .entry
            .tqe_next;
    }
    if c.is_null() && !quiet {
        cmdq_error_fmt(item, |message| {
            message.bytes(b"can't find client: ");
            message.bytes(name);
        });
    }
    crate::log_debug!("cmd_find_client: target {}, return {}", LogBytes::c_str(target), CPointer(c),);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pieces a person writes into a target, including every alias.
    const TARGET_PIECES: [&[u8]; 8] = [b"", b"s", b"=", b"{start}", b"{up-of}", b"1", b"\xff", b"$"];

    fn spec(session: Option<&[u8]>, window: Option<&[u8]>, pane: Option<&[u8]>) -> TargetSpec {
        let part = |name: Option<&[u8]>| name.map(|name| CString::new(name).unwrap());
        TargetSpec {
            session: part(session),
            window: part(window),
            pane: part(pane),
            ..TargetSpec::default()
        }
    }

    fn parsed(target: &[u8], kind: TargetKind) -> TargetSpec {
        TargetSpec::parse(&CString::new(target).unwrap(), kind)
    }

    /// Cases from the differential run against the C split (B5.F4
    /// evidence: 182,706 targets over a corpus of aliases, sigils, exact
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
                                    .as_bytes()
                                    .is_empty()
                            );
                        }
                    }
                }
            }
        }
    }

    /// Cases from the differential run against the C comparisons (B5.F4
    /// evidence: 18,600 client targets and 1,600 name pairs).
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
        assert_eq!(CPointer(core::ptr::null::<u8>()).to_string(), "(nil)");
        assert_eq!(CPointer(0x1234 as *const u8).to_string(), "0x1234");
    }
}
