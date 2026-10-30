//! Resolved target state, source selection and diagnostics from tmux `cmd-find.c`.
//! Byte syntax and ordered object searches live in private child modules;
//! orchestration preserves partial state rather than making lookup transactional.

use super::syntax::client_target_name;
use super::syntax::{relative_count, target_index};
use crate::config::options::OptionOwner;
use crate::mux::window::Direction;
use crate::platform::fnmatch;

/// Cardinality of a window-name search within one session, as used by
/// `cmd_find_get_window_with_session()`. Ambiguity retains the first link.
#[derive(Clone, Copy, PartialEq, Eq)]
enum NameMatch {
    Unmatched,
    Unique,
    Ambiguous,
}

/// Outcome of the named-part search stages in `cmd_find_target()`.
/// Missing names borrow the parsed spec until diagnostics own their bytes;
/// this describes already-mutated state, not a deferred transaction.
enum PartsLookup<'a> {
    Found,
    /// The target named no part, so it means the current state.
    Current,
    MissingWindow(&'a [u8]),
    MissingPane(&'a [u8]),
}

use super::TargetFinder;
use crate::client::{ClientRegistry, ClientTargets};
use crate::command::CommandBorrow;
use crate::command::queue::queues::CommandQueues;
use crate::mux::options::OptionViews;
use crate::mux::session::Session;
use crate::mux::{ModelRegistry, SessionChoice};
use crate::platform::log::LogBytes;
use crate::process::PaneProcessRegistry;

use crate::kernel::error::{CommandError, Error, Result, TargetObject};
use crate::kernel::log_key::LogKey;
use crate::kernel::model_key::{ClientKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::kernel::mouse::MouseEvent;
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::target::{FindFlags, ResolvedTarget, TargetKind};
use crate::mux::window::{Pane, WinLink, Window, Windows};
use crate::text::c_string_bytes;
use crate::{fatalx, log_debug};
use bstr::{BString, ByteSlice};

/// A resolved target: the session, winlink, window and pane a lookup found.
///
/// The objects are held by registry key, not address. A state kept across
/// commands (the marked pane, a queued item, an event payload) then reads
/// `None` once its object is freed, rather than a dangling address or a new
/// object that happens to reuse it.
/// Mirrors `struct cmd_find_state`; partial searches may intentionally hold
/// only some identities, while [`Self::is_valid`] requires one complete target.
#[derive(Copy, Clone)]
pub struct FindState {
    flags: FindFlags,
    target: ResolvedTarget,
}

impl Default for FindState {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Maps command lookup policy to the model's session preference in one place.
fn session_choice(flags: FindFlags) -> SessionChoice {
    if flags.contains(FindFlags::PREFER_UNATTACHED) {
        SessionChoice::PreferUnattached
    } else {
        SessionChoice::MostRecent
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

/// Owned non-empty byte components and fallback/exactness rules from
/// `cmd_find_target()`. Parsing does not resolve identities; separators can
/// forbid a fallback even when the corresponding component is absent.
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

impl TargetSpec {
    /// Splits `target` the way `cmd_find_target()` does: `session:window.pane`,
    /// looking for `.` after `:` when present. Without separators, a `$`, `@`
    /// or `%` sigil overrides `kind`; empty parts name nothing. Exact-name
    /// markers are removed before aliases, and all other bytes remain intact.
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

/// Owns one target component after alias substitution, or returns `None` for
/// an empty component. Part of the split performed by `cmd_find_target()`.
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

impl FindState {
    /// Returns the lookup policy without resolving or validating the target.
    pub(crate) fn flags(&self) -> FindFlags {
        self.flags
    }

    /// Nothing found and no flags: the all-zero state a calloc'ed or
    /// `memset` C structure started with. Its index remains `Some(0)` for
    /// readers of a default state; [`Self::clear`] instead leaves it unset.
    pub const EMPTY: Self = FindState {
        flags: FindFlags::empty(),
        target: ResolvedTarget::ZEROED,
    };

    /// Clears every target identity and marks the index unset, with the requested lookup flags.
    /// Port of `cmd_find_clear_state()`; unlike the default state, the index is absent.
    pub(crate) fn clear(&mut self, flags: FindFlags) {
        *self = Self {
            flags,
            target: ResolvedTarget::EMPTY,
        };
    }

    /// The window index, if one is set.
    pub(crate) fn index(&self) -> Option<i32> {
        self.target
            .index
    }

    /// Captures the stored identities and index without retaining or validating objects.
    /// Partial targets and stale keys remain data; lookup flags stay in command.
    pub(crate) fn snapshot(&self) -> ResolvedTarget {
        self.target
    }

    /// Restores target data and its independently stored lookup policy without validating liveness.
    pub(crate) fn from_target(target: ResolvedTarget, flags: FindFlags) -> Self {
        Self {
            flags,
            target,
        }
    }

    /// Selects this target for queued state only while its model relationships remain live.
    /// The returned value carries no lookup flags or registry ownership.
    pub(crate) fn live_snapshot(&self, registry: &ModelRegistry) -> Option<ResolvedTarget> {
        registry
            .target_is_live(&self.target)
            .then_some(self.target)
    }

    /// Replaces target data without changing this lookup's flags or checking liveness.
    pub(crate) fn import_target(&mut self, target: ResolvedTarget) {
        self.target = target;
    }

    /// Copies the source target and index while preserving this lookup's own flags.
    /// Port of `cmd_find_copy_state()`; copying keys does not retain registry objects.
    pub(crate) fn copy_from(&mut self, source: &Self) {
        self.target = source.target;
    }

    /// Returns the stored session key without checking whether it still resolves.
    #[inline]
    pub(crate) fn session_key(&self) -> Option<SessionKey> {
        self.target
            .session
    }

    /// The session found, or `None` once it is freed.
    pub(crate) fn session_in<'r>(&self, registry: &'r ModelRegistry) -> Option<&'r Session> {
        registry.session(
            self.target
                .session?,
        )
    }

    /// Returns the stored winlink key without checking whether it still resolves.
    #[inline]
    pub(crate) fn winlink_key(&self) -> Option<WinLinkKey> {
        self.target
            .winlink
    }

    /// The winlink found, or `None` once it is freed.
    pub(crate) fn winlink_in<'r>(&self, registry: &'r ModelRegistry) -> Option<&'r WinLink> {
        registry.winlink(
            self.target
                .winlink?,
        )
    }

    /// Records the winlink found.
    pub fn set_winlink(&mut self, winlink: Option<&WinLink>) {
        self.target
            .winlink = winlink.and_then(|winlink| winlink.key());
    }

    /// Returns the stored window key without checking whether it still resolves.
    #[inline]
    pub(crate) fn window_key(&self) -> Option<WindowKey> {
        self.target
            .window
    }

    /// The window found, or `None` once its storage is freed. A destroyed
    /// window whose panes are not freed yet still resolves.
    pub(crate) fn window_in<'r>(&self, registry: &'r ModelRegistry) -> Option<&'r Window> {
        registry.window_storage(
            self.target
                .window?,
        )
    }

    /// Returns the stored pane key without checking whether it still resolves.
    #[inline]
    pub(crate) fn pane_key(&self) -> Option<PaneKey> {
        self.target
            .pane
    }

    /// The pane found, or `None` once it is freed.
    pub(crate) fn pane_in<'r>(&self, registry: &'r ModelRegistry) -> Option<&'r Pane> {
        registry.pane(
            self.target
                .pane?,
        )
    }

    /// Records the pane found.
    pub fn set_pane(&mut self, pane: Option<&Pane>) {
        self.target
            .pane = pane.and_then(|pane| pane.key());
    }

    /// Checks that all stored identities still form one live target in the model registry.
    /// Port of `cmd_find_valid_state()`. Missing keys, a removed session name
    /// index, mismatched link/window or missing pane membership return false.
    pub(crate) fn is_valid(&self, command: CommandBorrow<'_>) -> bool {
        command
            .mux()
            .with_registry(|registry| {
                self.live_snapshot(registry)
                    .is_some()
            })
    }
    /// Logs each stored target part and the optional index under `prefix`.
    /// Port of `cmd_find_log_state()`; a stored link requires its window's
    /// retained storage to remain live, even after public identity removal.
    fn log(&self, command: CommandBorrow<'_>, prefix: &str) {
        command
            .mux()
            .with_registry(|registry| {
                registry
                    .targets()
                    .log(&self.target, prefix)
            });
    }

    /// Selects a session's current window, leaving the window index unset.
    /// Port of `cmd_find_from_session()`. Requires a live session/current link;
    /// clears the previous target, installs `flags`, and logs the selected parts.
    pub(crate) fn fill_from_session(&mut self, registry: &ModelRegistry, session: SessionKey, flags: FindFlags) {
        self.flags = flags;
        self.target = registry
            .targets()
            .session_target(session);
    }

    /// Selects a link and its active pane without replacing the unset index.
    /// Port of `cmd_find_from_winlink()`. Requires a live link/window; clears
    /// the previous target, installs `flags`, and logs the selected parts.
    pub(crate) fn fill_from_winlink(&mut self, registry: &ModelRegistry, winlink: WinLinkKey, flags: FindFlags) {
        self.flags = flags;
        self.target = registry
            .targets()
            .winlink_target(winlink);
    }

    /// Selects the best session containing a window and its active pane.
    /// Port of `cmd_find_from_window()`. No suitable session/link returns
    /// false with all parts cleared and `flags` kept; success records the
    /// link index and logs the state.
    pub(crate) fn fill_from_window(
        &mut self,
        registry: &ModelRegistry,
        window: WindowKey,
        flags: FindFlags,
    ) -> bool {
        self.flags = flags;
        let target = registry
            .targets()
            .window_target(window, session_choice(flags));
        self.target = target.unwrap_or(ResolvedTarget::EMPTY);
        target.is_some()
    }

    /// Selects an explicit pane in a link, including the link's actual index.
    /// Port of `cmd_find_from_winlink_pane()`. Requires a live link/window;
    /// stores the supplied pane without membership validation and logs after
    /// replacing all parts and lookup flags.
    pub(crate) fn fill_from_winlink_pane(
        &mut self,
        registry: &ModelRegistry,
        winlink: WinLinkKey,
        pane: PaneKey,
        flags: FindFlags,
    ) {
        self.flags = flags;
        self.target = registry
            .targets()
            .winlink_pane_target(winlink, pane);
    }

    /// Selects a pane through its window's best session.
    /// Port of `cmd_find_from_pane()`. Requires a live pane/window; no suitable
    /// session/link clears the target and returns false. Success replaces the
    /// active pane with the supplied pane, then logs the state.
    pub(crate) fn fill_from_pane(&mut self, registry: &ModelRegistry, pane: PaneKey, flags: FindFlags) -> bool {
        self.flags = flags;
        let target = registry
            .targets()
            .pane_target(pane, session_choice(flags));
        self.target = target.unwrap_or(ResolvedTarget::EMPTY);
        target.is_some()
    }

    /// Selects an attached client's current target, then its containing session, then the best session.
    /// Port of `cmd_find_from_client()`. A supplied client key must be live;
    /// absence or failed containing-pane lookup falls back to the best session.
    /// No eligible fallback returns false. Clears and logs through the chosen
    /// source; a containing pane selects its session's current window, not its own.
    pub(crate) fn fill_from_client(
        &mut self,
        models: &ModelRegistry,
        processes: &PaneProcessRegistry,
        clients: &ClientRegistry,
        client: Option<ClientKey>,
        flags: FindFlags,
    ) -> bool {
        self.flags = flags;
        let target = ClientTargets::new(models, processes, clients).client_target(client, session_choice(flags));
        self.target = target.unwrap_or(ResolvedTarget::EMPTY);
        target.is_some()
    }

    /// Selects a mouse pane without assigning a window index.
    /// Port of `cmd_find_from_mouse()`. Missing IDs, foreign window membership
    /// or another modal pane return false after clearing all parts. Success
    /// records the live mouse target and logs it; supplied flags survive both paths.
    pub(crate) fn fill_from_mouse(
        &mut self,
        registry: &ModelRegistry,
        mouse: &MouseEvent,
        flags: FindFlags,
    ) -> bool {
        self.flags = flags;
        let target = registry
            .targets()
            .mouse_target(mouse);
        self.target = target.unwrap_or(ResolvedTarget::EMPTY);
        target.is_some()
    }
    /// Resolves current, active-client, mouse, marked or named-part targets
    /// in `cmd_find_target()` order. Requires live current context and queue
    /// item; errors retain partial state. Missing active-client context is
    /// reported even when quiet, while other branches use the quiet policy.
    fn resolve(
        &mut self,
        command: CommandBorrow<'_>,
        item: QueueItemId,
        current: &FindState,
        target: &[u8],
        kind: TargetKind,
    ) -> Result<()> {
        match target {
            b"" => {
                self.use_current(current);
                Ok(())
            }
            b"@" | b"{active}" | b"{current}" => {
                let client = CommandQueues::new(command)
                    .item(item)
                    .client_key();
                let session = command
                    .clients()
                    .with_clients(|clients| {
                        clients
                            .client(client?)?
                            .session_key()
                    });
                let Some(session) = session else {
                    // Reported even when quiet.
                    let error = Error::from(CommandError::TargetCurrentMissing {
                        object: TargetObject::Client,
                    });
                    CommandQueues::new(command)
                        .item(item)
                        .report(&error);
                    return Err(error);
                };
                // The client's session, not the queued current one: the two may differ.
                self.target
                    .session = Some(session);
                command
                    .mux()
                    .with_registry(|registry| {
                        self.target
                            .winlink = registry
                            .session(session)
                            .expect("current session is live")
                            .current_key();
                        let winlink = registry
                            .winlink(
                                self.target
                                    .winlink
                                    .expect("current session has a link"),
                            )
                            .expect("current link is live");
                        self.target
                            .window = winlink.window_key();
                        registry
                            .targets()
                            .use_active_pane(&mut self.target);
                    });
                Ok(())
            }
            b"=" | b"{mouse}" => self.resolve_mouse_target(command, item, kind),
            b"~" | b"{marked}" => {
                let mux = command
                    .mux()
                    .mux();
                if !mux.has_valid_mark() {
                    let error = Error::from(CommandError::TargetMarkedMissing);
                    cmd_find_report(command, item, self.flags, &error);
                    return Err(error);
                }
                let marked = mux.marked();
                self.import_target(marked.snapshot());
                Ok(())
            }
            _ => self.resolve_parts(command, item, current, target, kind),
        }
    }

    /// Copies the current state; a window index target leaves the index unset.
    /// Mirrors the empty-target branch of `cmd_find_target()` without changing
    /// the destination flags or checking the source's registry liveness.
    fn use_current(&mut self, current: &FindState) {
        self.copy_from(current);
        let flags = self.flags;
        if flags.contains(FindFlags::WINDOW_INDEX) {
            self.target
                .index = None;
        }
    }

    /// Resolves the mouse target: the pane under the mouse for a pane target,
    /// otherwise its window (or its session's current one) and active pane.
    /// Mirrors `cmd_find_target()`'s mouse branch. Requires a live queue item;
    /// a missing pane returns `TargetMouseMissing`, reported unless quiet.
    /// Assignments from earlier mouse lookup stages remain observable on failure.
    fn resolve_mouse_target(
        &mut self,
        command: CommandBorrow<'_>,
        item: QueueItemId,
        kind: TargetKind,
    ) -> Result<()> {
        let state = CommandQueues::new(command)
            .item(item)
            .state();
        let mouse = state.mouse_event();
        let mux = command.mux();
        let resolved = &mut self.target;
        if kind == TargetKind::Pane {
            let (session, target) = mux.with_registry(|registry| {
                registry
                    .targets()
                    .mouse_pane(&mouse)
            });
            if let Some(session) = session {
                resolved.session = Some(session);
            }
            resolved.winlink = target.map(|(winlink, _)| winlink);
            resolved.pane = target.map(|(_, pane)| pane);
            if let Some((winlink, _)) = target {
                resolved.window = mux.with_registry(|registry| {
                    registry
                        .winlink(winlink)
                        .expect("mouse link is live")
                        .window_key()
                });
                return Ok(());
            }
        }
        mux.with_registry(|registry| {
            let (session, winlink) = registry
                .targets()
                .mouse_window(&mouse);
            if let Some(session) = session {
                resolved.session = Some(session);
            }
            resolved.winlink = winlink.or_else(|| {
                registry
                    .session(resolved.session?)
                    .and_then(Session::current_key)
            });
            if let Some(winlink) = resolved.winlink {
                resolved.window = registry
                    .winlink(winlink)
                    .expect("mouse link is live")
                    .window_key();
                registry
                    .targets()
                    .use_active_pane(resolved);
            }
        });
        if resolved
            .pane
            .is_none()
        {
            let error = Error::from(CommandError::TargetMouseMissing);
            cmd_find_report(command, item, self.flags, &error);
            return Err(error);
        }
        Ok(())
    }
    /// Resolves the non-empty parts of [`TargetSpec::parse`] in session,
    /// window, pane order, preserving `cmd_find_target()` fallback precedence.
    /// Requires live current context and queue item. Exactness changes flags
    /// before pane/index refusal; failures report unless quiet and keep earlier
    /// state assignments, returning the first missing part's byte-name error.
    fn resolve_parts(
        &mut self,
        command: CommandBorrow<'_>,
        item: QueueItemId,
        current: &FindState,
        target: &[u8],
        kind: TargetKind,
    ) -> Result<()> {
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
            log_debug!("cmd_find_target: target {} is {}", LogBytes::new(target), LogBytes::new(&named),);
        }
        if pane.is_some() && flags.contains(FindFlags::WINDOW_INDEX) {
            let error = Error::from(CommandError::TargetPaneForbidden);
            cmd_find_report(command, item, flags, &error);
            return Err(error);
        }

        // Step 2: a session first, then a window and pane inside it; without a
        // session, a window or pane may fall back as the spec allows.
        if let Some(session) = session
            && !self.get_session(command, session)
        {
            let error = Error::from(CommandError::TargetNotFound {
                object: TargetObject::Session,
                name: BString::from(session.as_slice()),
            });
            cmd_find_report(command, item, flags, &error);
            return Err(error);
        }
        let lookup = self.lookup_parts(command, current, &spec);

        // Step 3: report only the first failed component, preserving earlier target assignments.
        let failure = match lookup {
            PartsLookup::Found => return Ok(()),
            PartsLookup::Current => {
                self.use_current(current);
                return Ok(());
            }
            PartsLookup::MissingWindow(name) => CommandError::TargetNotFound {
                object: TargetObject::Window,
                name: BString::from(name),
            },
            PartsLookup::MissingPane(name) => CommandError::TargetNotFound {
                object: TargetObject::Pane,
                name: BString::from(name),
            },
        };
        let error = Error::from(failure);
        cmd_find_report(command, item, flags, &error);
        Err(error)
    }

    /// Resolves window/pane components after the explicit session pass of `cmd_find_target()`.
    /// Borrowed missing names refer to `spec`; every failed pass retains its partial model assignments.
    fn lookup_parts<'a>(
        &mut self,
        command: CommandBorrow<'_>,
        current: &FindState,
        spec: &'a TargetSpec,
    ) -> PartsLookup<'a> {
        match (
            spec.session
                .as_deref(),
            spec.window
                .as_deref(),
            spec.pane
                .as_deref(),
        ) {
            (Some(_), None, None) => {
                self.target
                    .index = None;
                command
                    .mux()
                    .with_registry(|registry| {
                        registry
                            .targets()
                            .use_session_current(&mut self.target)
                    });
                PartsLookup::Found
            }
            (Some(_), Some(window), None) => {
                if self.get_window_with_session(command, window) {
                    self.select_active_pane(command);
                    PartsLookup::Found
                } else {
                    PartsLookup::MissingWindow(window)
                }
            }
            (Some(_), None, Some(pane)) => {
                if self.get_pane_with_session(command, pane) {
                    PartsLookup::Found
                } else {
                    PartsLookup::MissingPane(pane)
                }
            }
            (Some(_), Some(window), Some(pane)) => {
                if !self.get_window_with_session(command, window) {
                    PartsLookup::MissingWindow(window)
                } else if self.get_pane_with_window(command, pane) {
                    PartsLookup::Found
                } else {
                    PartsLookup::MissingPane(pane)
                }
            }
            (None, Some(window), Some(pane)) => {
                if !self.get_window(command, current, window, spec.window_only) {
                    PartsLookup::MissingWindow(window)
                } else if self.get_pane_with_window(command, pane) {
                    PartsLookup::Found
                } else {
                    PartsLookup::MissingPane(pane)
                }
            }
            (None, Some(window), None) => {
                if self.get_window(command, current, window, spec.window_only) {
                    self.select_active_pane(command);
                    PartsLookup::Found
                } else {
                    PartsLookup::MissingWindow(window)
                }
            }
            (None, None, Some(pane)) => {
                if self.get_pane(command, current, pane, spec.pane_only) {
                    PartsLookup::Found
                } else {
                    PartsLookup::MissingPane(pane)
                }
            }
            (None, None, None) => PartsLookup::Current,
        }
    }

    /// Completes a window-only lookup with its active pane under one short model borrow.
    /// A missing link (index-only lookup) leaves the previous pane unchanged, as in `cmd_find_target()`.
    /// # Panics
    /// A selected link and its window must remain live.
    fn select_active_pane(&mut self, command: CommandBorrow<'_>) {
        command
            .mux()
            .with_registry(|registry| {
                registry
                    .targets()
                    .use_active_pane(&mut self.target)
            });
    }

    /// Scans the stored live session's links in order using a name predicate.
    /// No match clears the link; ambiguity retains the first matching link
    /// without committing its window/index. A unique match commits both.
    /// Implements the name passes of `cmd_find_get_window_with_session()`.
    fn match_winlink(&mut self, registry: &ModelRegistry, matches: impl Fn(&[u8]) -> bool) -> NameMatch {
        self.target
            .winlink = None;
        let session = registry
            .session(
                self.target
                    .session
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
            if matches(window.name()) {
                if self
                    .target
                    .winlink
                    .is_some()
                {
                    return NameMatch::Ambiguous;
                }
                self.target
                    .winlink = Some(key);
            }
        }
        if self
            .target
            .winlink
            .is_none()
        {
            return NameMatch::Unmatched;
        }
        registry
            .targets()
            .use_winlink(&mut self.target);
        NameMatch::Unique
    }

    /// Resolves a session by ID, exact name, attached client, unique prefix,
    /// then unique pattern. Logs the search and replaces the stored session;
    /// a miss or ambiguity leaves it unset without reporting an error.
    /// Port of `cmd_find_get_session()`.
    fn get_session(&mut self, command: CommandBorrow<'_>, name: &[u8]) -> bool {
        log_debug!("cmd_find_get_session: {}", LogBytes::new(name));
        self.target
            .session = command
            .clients()
            .with_registry_and_clients(|models, clients| {
                TargetFinder::new(models)
                    .session_target(clients, name, self.flags)
                    .ok()
            });
        self.target
            .session
            .is_some()
    }

    /// Resolves a window ID globally, otherwise searches `current`'s session,
    /// then allows a session-name fallback unless `only`. Logs and updates
    /// parts in search order; false retains the last attempted partial state.
    /// Port of `cmd_find_get_window()`.
    fn get_window(&mut self, command: CommandBorrow<'_>, current: &FindState, name: &[u8], only: bool) -> bool {
        log_debug!("cmd_find_get_window: {}", LogBytes::new(name));
        if name.starts_with(b"@") {
            return command
                .mux()
                .with_registry(|registry| {
                    self.target
                        .window = TargetFinder::new(registry).window_id(name);
                    self.target
                        .window
                        .is_some()
                        && registry
                            .targets()
                            .best_session_with_window(&mut self.target, session_choice(self.flags))
                });
        }
        // Not an ID, so look in the current session.
        self.target
            .session = current
            .target
            .session;
        if self.get_window_with_session(command, name) {
            return true;
        }
        if !only && self.get_session(command, name) {
            command
                .mux()
                .with_registry(|registry| {
                    let session = registry
                        .session(
                            self.target
                                .session
                                .expect("matched session"),
                        )
                        .expect("matched session is live");
                    self.target
                        .winlink = session.current_key();
                    let index = self
                        .target
                        .index;
                    registry
                        .targets()
                        .use_winlink(&mut self.target);
                    if self
                        .flags
                        .contains(FindFlags::WINDOW_INDEX)
                    {
                        self.target
                            .index = index;
                    }
                });
            return true;
        }
        false
    }

    /// Searches a stored live session in ID, relative, special, numeric index,
    /// exact name, unique prefix and unique pattern order. Exact mode skips
    /// relative/special/inexact forms; index mode can succeed without a link.
    /// Logs and mutates parts as each pass proceeds, retaining partial state
    /// on missing, ambiguous or invalid targets rather than rolling back.
    /// Port of `cmd_find_get_window_with_session()`.
    /// # Panics
    /// Requires a live stored session with a live current link; all selected links must belong to it.
    fn get_window_with_session(&mut self, command: CommandBorrow<'_>, name: &[u8]) -> bool {
        log_debug!("cmd_find_get_window_with_session: {}", LogBytes::new(name),);
        command
            .mux()
            .with_registry(|registry| {
                // Step 1: install the current link as fallback before ID or index-only lookup.
                let text = name;
                let flags = self.flags;
                let exact = flags.contains(FindFlags::EXACT_WINDOW);
                let session_key = self
                    .target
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
                self.target
                    .winlink = Some(current_winlink);
                self.target
                    .window = current_winlink_ref.window_key();

                if text.starts_with(b"@") {
                    self.target
                        .window = TargetFinder::new(registry).window_id(name);
                    let Some(window) = self
                        .target
                        .window
                    else {
                        return false;
                    };
                    if !registry
                        .session_records()
                        .has_window(session_key, window)
                    {
                        return false;
                    }
                    return registry
                        .targets()
                        .best_winlink_with_window(&mut self.target);
                }

                // Step 2: relative and special selectors take precedence over indexes and names.
                if !exact
                    && let Some((&sign, digits)) = text.split_first()
                    && (sign == b'+' || sign == b'-')
                {
                    let Some(count) = relative_count(digits) else {
                        return false;
                    };
                    return self.select_relative_window(
                        registry,
                        current_winlink,
                        current_winlink_ref.index(),
                        count,
                        sign,
                    );
                }

                // Step 3: special selectors and indexes precede exact, prefix and pattern name matches.
                self.match_window_selector(registry, session, name, exact)
            })
    }

    /// Runs `cmd_find_get_window_with_session()`'s non-ID, non-relative selector passes under one borrow.
    /// Special selectors terminate even on failure; missing numeric links may still denote a valid index.
    /// # Panics
    /// The supplied session must be the stored target session, with live indexed links and windows.
    fn match_window_selector(
        &mut self,
        registry: &ModelRegistry,
        session: &Session,
        text: &[u8],
        exact: bool,
    ) -> bool {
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
                self.target
                    .winlink = winlink;
                if winlink.is_none() {
                    return false;
                }
                registry
                    .targets()
                    .use_winlink(&mut self.target);
                return true;
            }
        }
        if !text.starts_with(b"+")
            && !text.starts_with(b"-")
            && let Some(index) = target_index(text)
        {
            self.target
                .winlink = session.winlink_at_index(index);
            if self
                .target
                .winlink
                .is_some()
            {
                registry
                    .targets()
                    .use_winlink(&mut self.target);
                return true;
            }
            if self
                .flags
                .contains(FindFlags::WINDOW_INDEX)
            {
                self.target
                    .index = Some(index);
                return true;
            }
        }
        self.match_window_name(registry, text, exact)
    }

    /// Runs `cmd_find_get_window_with_session()`'s exact → prefix → pattern name passes.
    /// Ambiguity stops immediately and retains the first matching link; exact mode skips inexact passes.
    /// # Panics
    /// The target session and its indexed links/windows must remain live in this registry borrow.
    fn match_window_name(&mut self, registry: &ModelRegistry, name: &[u8], exact: bool) -> bool {
        match self.match_winlink(registry, |window_name| window_name == name) {
            NameMatch::Unique => return true,
            NameMatch::Ambiguous => return false,
            NameMatch::Unmatched if exact => return false,
            NameMatch::Unmatched => {}
        }
        match self.match_winlink(registry, |window_name| window_name.starts_with(name)) {
            NameMatch::Unique => return true,
            NameMatch::Ambiguous => return false,
            NameMatch::Unmatched => {}
        }
        self.match_winlink(registry, |window_name| cmd_find_pattern_matches(name, window_name))
            == NameMatch::Unique
    }

    /// Resolves a parsed offset from `cmd_find_get_window_with_session()` within its existing registry borrow.
    /// Index-only targets need not exist but must fit an int; ordinary targets wrap in link order.
    /// # Panics
    /// The target session and current link must be live and contain at least one window.
    fn select_relative_window(
        &mut self,
        registry: &ModelRegistry,
        current_winlink: WinLinkKey,
        current_index: i32,
        count: i32,
        sign: u8,
    ) -> bool {
        if self
            .flags
            .contains(FindFlags::WINDOW_INDEX)
        {
            let index = if sign == b'+' {
                current_index.checked_add(count)
            } else {
                (count <= current_index).then(|| current_index - count)
            };
            let Some(index) = index else { return false };
            self.target
                .index = Some(index);
            return true;
        }
        let session = self
            .target
            .session
            .expect("target has a session");
        self.target
            .winlink = Some(
            registry
                .winlinks()
                .advance_winlink(current_winlink, session, count, sign == b'+'),
        );
        registry
            .targets()
            .use_winlink(&mut self.target);
        true
    }

    /// Resolves a pane ID globally, otherwise searches `current`'s window,
    /// then allows a window/session fallback unless `only`. The current
    /// target must supply live context. Logs and retains partial state on
    /// failure; successful fallback selects the window's active pane.
    /// Port of `cmd_find_get_pane()`.
    fn get_pane(&mut self, command: CommandBorrow<'_>, current: &FindState, name: &[u8], only: bool) -> bool {
        log_debug!("cmd_find_get_pane: {}", LogBytes::new(name));
        if name.starts_with(b"%") {
            return command
                .mux()
                .with_registry(|registry| {
                    self.target
                        .pane = TargetFinder::new(registry).pane_id(name);
                    let Some(key) = self
                        .target
                        .pane
                    else {
                        return false;
                    };
                    self.target
                        .window = registry
                        .pane(key)
                        .expect("matched pane is live")
                        .window_key();
                    registry
                        .targets()
                        .best_session_with_window(&mut self.target, session_choice(self.flags))
                });
        }
        // Not an ID: only the place to look comes from the current state; the
        // pane is what this lookup finds.
        self.copy_from(current);
        self.set_pane(None);
        if self.get_pane_with_window(command, name) {
            return true;
        }
        if !only && self.get_window(command, current, name, false) {
            command
                .mux()
                .with_registry(|registry| {
                    registry
                        .targets()
                        .use_active_pane(&mut self.target)
                });
            return true;
        }
        false
    }

    /// Resolves a pane ID through a link in the stored session, otherwise
    /// searches its current window. Requires a live session with a current
    /// link; logs and keeps partial state when lookup fails.
    /// Port of `cmd_find_get_pane_with_session()`.
    fn get_pane_with_session(&mut self, command: CommandBorrow<'_>, name: &[u8]) -> bool {
        log_debug!("cmd_find_get_pane_with_session: {}", LogBytes::new(name),);
        if name.starts_with(b"%") {
            return command
                .mux()
                .with_registry(|registry| {
                    self.target
                        .pane = TargetFinder::new(registry).pane_id(name);
                    let Some(key) = self
                        .target
                        .pane
                    else {
                        return false;
                    };
                    self.target
                        .window = registry
                        .pane(key)
                        .expect("matched pane is live")
                        .window_key();
                    registry
                        .targets()
                        .best_winlink_with_window(&mut self.target)
                });
        }
        command
            .mux()
            .with_registry(|registry| {
                let session = registry
                    .session(
                        self.target
                            .session
                            .expect("target has a session"),
                    )
                    .expect("target session is live");
                self.target
                    .winlink = session.current_key();
                registry
                    .targets()
                    .use_winlink(&mut self.target);
            });
        self.get_pane_with_window(command, name)
    }

    /// Searches a stored live window in ID, special/history/direction,
    /// relative, base-adjusted index and pane-string order. Relative targets
    /// require an active pane. Logs and retains the last assigned pane even
    /// when a global ID fails window membership; no rollback or reporting.
    /// Port of `cmd_find_get_pane_with_window()`.
    /// # Panics
    /// The stored window must remain live; relative selectors require its active pane.
    fn get_pane_with_window(&mut self, command: CommandBorrow<'_>, name: &[u8]) -> bool {
        log_debug!("cmd_find_get_pane_with_window: {}", LogBytes::new(name),);
        let text = name;
        let mux = command.mux();
        let resolved = &mut self.target;

        // Step 1: global IDs retain their matched pane even when window membership fails.
        if text.starts_with(b"%") {
            return mux.with_registry(|registry| {
                resolved.pane = TargetFinder::new(registry).pane_id(name);
                let Some(key) = resolved.pane else {
                    return false;
                };
                registry
                    .pane(key)
                    .expect("matched pane is live")
                    .window_key()
                    == resolved.window
            });
        }

        // Step 2: history and directional forms take precedence over relative/numeric indexes.
        match text {
            b"!" => {
                resolved.pane = mux.with_registry(|registry| {
                    let window = registry
                        .window(
                            resolved
                                .window
                                .expect("target has a window"),
                        )
                        .expect("target window is live");
                    window
                        .history_keys()
                        .next()
                });
                return resolved
                    .pane
                    .is_some();
            }
            b"{up-of}" | b"{down-of}" | b"{left-of}" | b"{right-of}" => {
                return self.select_directional_pane(command, text);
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
            resolved.pane = mux.with_registry(|registry| {
                let window = registry
                    .window(
                        resolved
                            .window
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

        // Step 3: base-adjusted indexes fall back to pane descriptions only when no pane matched.
        self.match_pane_index_or_description(command, name)
    }

    /// Runs `cmd_find_get_pane_with_window()`'s numeric-index then description fallback at its original reads.
    /// A failed index lookup leaves the pane unset before the description search replaces it.
    /// # Panics
    /// The stored target must identify a live window for its base-index option and pane lookup.
    fn match_pane_index_or_description(&mut self, command: CommandBorrow<'_>, name: &[u8]) -> bool {
        let mux = command.mux();
        let window_key = self
            .target
            .window
            .expect("target has a window");
        if let Some(index) = target_index(name) {
            // From 0 to `INT_MAX`, so it fits the unsigned index as it is.
            let base = OptionViews::new(mux.mux(), mux.globals())
                .at(OptionOwner::Window(window_key))
                .number(b"pane-base-index") as u32;
            self.target
                .pane = mux.with_registry(|registry| {
                registry
                    .window(window_key)
                    .expect("target window is live")
                    .pane_at_index(index as u32, base)
            });
            if self
                .target
                .pane
                .is_some()
            {
                return true;
            }
        }

        let pane = Windows::new(mux).find_string(window_key, name);
        self.target
            .pane = pane;
        pane.is_some()
    }

    /// Resolves directional forms relative to the stored window's active pane.
    /// Port of `cmd_find_get_pane_with_window()`; status/scrollbar policy is read at its original point.
    /// # Panics
    /// The target window and any selected active pane must remain live.
    fn select_directional_pane(&mut self, command: CommandBorrow<'_>, text: &[u8]) -> bool {
        let direction = match text {
            b"{up-of}" => Direction::Up,
            b"{down-of}" => Direction::Down,
            b"{left-of}" => Direction::Left,
            _ => Direction::Right,
        };
        let key = self
            .target
            .window
            .expect("target has a window");
        let mux = command.mux();
        let status = Windows::new(mux).pane_status(key);
        self.target
            .pane = mux.with_registry(|registry| {
            let window = registry
                .window(key)
                .expect("target window is live");
            let active = registry
                .pane(window.active_key()?)
                .expect("active pane is live");
            let modes = active.scrollbar_modes(registry, window);
            window.adjacent_pane(registry, mux.screens(), active, direction, status, modes.active_hides)
        });
        self.target
            .pane
            .is_some()
    }
}

/// Applies the case-sensitive `fnmatch(3)` window-name pass from
/// `cmd_find_get_window_with_session()` to raw bytes.
fn cmd_find_pattern_matches(pattern: &[u8], name: &[u8]) -> bool {
    fnmatch::matches(pattern, name, false)
}

/// Resolves an optional byte target without C-string storage or pointer outputs.
/// Port of `cmd_find_target()`. Selects marked, queued or client context before
/// resolving syntax, truncating input at NUL. Reports ordinary errors unless
/// quiet; missing active-client targets still report. `CAN_FAIL` implies quiet
/// and returns the partially updated state instead of an error. Invalid chosen
/// current state is fatal; lookup side effects and reports are not rolled back.
pub(crate) fn find_target_bytes(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    current: FindState,
    target: Option<&[u8]>,
    kind: TargetKind,
    mut flags: FindFlags,
) -> Result<FindState> {
    if flags.contains(FindFlags::CAN_FAIL) {
        flags |= FindFlags::QUIET;
    }
    let target = target.map(c_string_bytes);
    log_debug!(
        "cmd_find_target: target {}, type {}, item {}, flags {}",
        LogBytes::new(target.unwrap_or(b"none")),
        match kind {
            TargetKind::Pane => "pane",
            TargetKind::Window => "window",
            TargetKind::Session => "session",
        },
        format_args!("{item:?}"),
        find_flag_names(flags),
    );
    let mut state = FindState::default();
    state.clear(flags);

    let resolved = match cmd_find_pick_current(command, item, current, flags) {
        Ok(current) => {
            if !current.is_valid(command) {
                fatalx!("invalid current find state");
            }
            state.resolve(command, item, &current, target.unwrap_or_default(), kind)
        }
        Err(error) => Err(error),
    };

    match resolved {
        Ok(()) => {
            state.log(command, "cmd_find_target");
            Ok(state)
        }
        Err(error) => {
            log_debug!("cmd_find_target: error");
            if flags.contains(FindFlags::CAN_FAIL) {
                Ok(state)
            } else {
                Err(error)
            }
        }
    }
}

/// `flags` as `cmd_find_target` logs them: comma-separated names, or `NONE`.
/// Preserves tmux's flag order and omits unset bits without changing the flags.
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

/// Selects live current context in marked, queue, then client/fallback order
/// for `cmd_find_target()`. Requires a live queue item when client context is
/// needed. Reports `TargetCurrentUnavailable` unless quiet, then returns it.
fn cmd_find_pick_current(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    current: FindState,
    flags: FindFlags,
) -> Result<FindState> {
    let mux = command
        .mux()
        .mux();
    if mux.has_valid_mark() && flags.contains(FindFlags::DEFAULT_MARKED) {
        log_debug!("cmd_find_target: current is marked pane");
        let mut marked = FindState::default();
        marked.import_target(
            mux.marked()
                .snapshot(),
        );
        return Ok(marked);
    }
    if current.is_valid(command) {
        log_debug!("cmd_find_target: current is from queue");
        return Ok(current);
    }
    let mut from_client = FindState::default();
    let client = CommandQueues::new(command)
        .item(item)
        .client_key();
    let found = command
        .mux()
        .with_registry_and_pane_process(|models, processes| {
            command
                .clients()
                .with_clients(|clients| from_client.fill_from_client(models, processes, clients, client, flags))
        });
    if found {
        log_debug!("cmd_find_target: current is from client");
        return Ok(from_client);
    }
    let error = Error::from(CommandError::TargetCurrentUnavailable);
    cmd_find_report(command, item, flags, &error);
    Err(error)
}

/// Reports a failed lookup, unless `flags` ask for quiet.
/// Requires a live queue item; preserves the `cmd_find_target()` diagnostic
/// policy without clearing partial target state.
fn cmd_find_report(command: CommandBorrow<'_>, item: QueueItemId, flags: FindFlags, error: &Error) {
    if !flags.contains(FindFlags::QUIET) {
        CommandQueues::new(command)
            .item(item)
            .report(error);
    }
}

/// The attached client `target` names (see [`super::syntax::client_target_matches`]), or
/// the current one when `target` is absent. Unless `quiet`, a miss is reported.
/// Port of `cmd_find_client()` and `cmd_find_current_client()`. Requires a live
/// queue item; truncates at NUL, accepts one trailing colon and returns a
/// `TargetNotFound` or `TargetCurrentMissing` error on a miss. Logs the final
/// diagnostic key after reporting without retaining the client object.
pub(crate) fn find_client(
    command: CommandBorrow<'_>,
    item: QueueItemId,
    target: Option<&[u8]>,
    quiet: bool,
) -> Result<ClientKey> {
    let name = target
        .map(c_string_bytes)
        .map(client_target_name);
    let current = CommandQueues::new(command)
        .item(item)
        .client_key();
    let key = command
        .mux()
        .with_registry_and_pane_process(|models, processes| {
            command
                .clients()
                .with_clients(|clients| match name {
                    Some(name) => TargetFinder::client_target(clients, name),
                    None => ClientTargets::new(models, processes, clients).current_client(current),
                })
        });
    let result = match key {
        Some(key) => Ok(key),
        None => {
            let error = Error::from(match name {
                Some(name) => CommandError::TargetNotFound {
                    object: TargetObject::Client,
                    name: BString::from(name),
                },
                None => CommandError::TargetCurrentMissing {
                    object: TargetObject::Client,
                },
            });
            if !quiet {
                CommandQueues::new(command)
                    .item(item)
                    .report(&error);
            }
            Err(error)
        }
    };
    let found = LogKey::new(key);
    if let Some(name) = name {
        log_debug!("cmd_find_client: target {}, return {}", LogBytes::new(name), found);
    } else {
        log_debug!("cmd_find_current_client: no target, return {}", found);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    mod target_snapshots {
        use super::*;

        #[test]
        fn zeroed_target_matches_the_default_command_snapshot() {
            assert_eq!(ResolvedTarget::ZEROED, FindState::default().snapshot());
        }
    }

    use crate::command::test_support::CommandFixture;
    use crate::command::test_support::{has_no_identity, insert_session, link_window};
    use crate::mux::test_support::model_registry;

    mod syntax {
        use super::super::{TargetKind, TargetSpec};
        use bstr::BString;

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
    }

    mod lookup {
        use super::super::{FindFlags, FindState, TargetFinder};
        use crate::command::test_support::root::clients::register_test_client_with_session;
        use crate::command::test_support::test_core;
        use crate::command::test_support::{insert_session, link_window};
        use crate::kernel::error::{Code, CommandError};
        use crate::kernel::geometry::{Point, Size};
        use crate::kernel::target::ResolvedTarget;
        use crate::server::layout_fix::resize_pane;

        /// Given indexed byte-named sessions, when resolving names, then exact, client, prefix and pattern order survives.
        #[test]
        fn session_lookup_preserves_precedence() {
            // Given
            let core = test_core();
            let alpine = core
                .client_borrow()
                .with_registry_and_clients_mut(|models, clients| {
                    let alpha = insert_session(models, b"alpha", 0, 1);
                    let alpine = insert_session(models, b"alpine", 0, 2);
                    let raw = insert_session(models, b"\xff", 0, 3);
                    let flags = FindFlags::empty();
                    // When / Then
                    let finder = TargetFinder::new(models);
                    assert_eq!(
                        finder
                            .session_target(clients, b"alpha", flags)
                            .ok(),
                        Some(alpha)
                    );
                    assert_eq!(
                        finder
                            .session_target(clients, b"alph", flags)
                            .ok(),
                        Some(alpha)
                    );
                    for name in [b"al".as_slice(), b"al*"] {
                        let error = finder
                            .session_target(clients, name, flags)
                            .unwrap_err();
                        assert!(matches!(error.code(), Code::Command(CommandError::TargetAmbiguous)));
                    }
                    assert_eq!(
                        finder
                            .session_target(clients, b"*ne", flags)
                            .ok(),
                        Some(alpine)
                    );
                    let error = finder
                        .session_target(clients, b"alph", FindFlags::EXACT_SESSION)
                        .unwrap_err();
                    assert!(matches!(error.code(), Code::Command(CommandError::TargetMissing)));
                    assert_eq!(
                        finder
                            .session_target(clients, b"$0", flags)
                            .ok(),
                        Some(alpha)
                    );
                    let error = finder
                        .session_target(clients, b"$4294967296", flags)
                        .unwrap_err();
                    assert!(matches!(error.code(), Code::Command(CommandError::TargetMissing)));
                    assert_eq!(
                        finder
                            .session_target(clients, b"\xff", flags)
                            .ok(),
                        Some(raw)
                    );
                    alpine
                });
            let client = register_test_client_with_session(&core, b"alph", alpine);
            core.client_borrow()
                .with_registry_and_clients(|models, clients| {
                    assert_eq!(TargetFinder::client_target(clients, b"alph:"), Some(client));
                    assert_eq!(
                        TargetFinder::new(models)
                            .session_target(clients, b"alph", FindFlags::EXACT_SESSION)
                            .ok(),
                        Some(alpine)
                    );
                });
        }

        #[test]
        fn window_lookup_preserves_index_offsets_specials_and_ambiguous_partial_state() {
            let core = test_core();
            let session = core
                .mux_borrow()
                .with_registry_mut(|registry| insert_session(registry, b"session", 0, 0));
            let first = link_window(core.server_borrow(), session, 2, b"alpha");
            let second = link_window(core.server_borrow(), session, 5, b"alpine");
            let last = link_window(core.server_borrow(), session, 9, b"omega");
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    crate::mux::test_support::session::last_windows_mut(
                        registry
                            .session_mut(session)
                            .unwrap(),
                    )
                    .push(second);
                });
            let mut state = FindState {
                target: ResolvedTarget {
                    session: Some(session),
                    ..ResolvedTarget::ZEROED
                },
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
                assert!(state.get_window_with_session(core.command_borrow(), name));
                assert_eq!(
                    state
                        .target
                        .winlink,
                    Some(link)
                );
            }
            assert!(!state.get_window_with_session(core.command_borrow(), b"al"));
            assert_eq!(
                state
                    .target
                    .winlink,
                Some(first)
            );
            state.flags = FindFlags::EXACT_WINDOW;
            assert!(!state.get_window_with_session(core.command_borrow(), b"ome"));
            assert!(state.get_window_with_session(core.command_borrow(), b"omega"));
            state.flags = FindFlags::WINDOW_INDEX;
            assert!(state.get_window_with_session(core.command_borrow(), b"+7"));
            assert_eq!(state.index(), Some(9));
            assert_eq!(
                state
                    .target
                    .winlink,
                Some(first)
            );
            assert!(state.get_window_with_session(core.command_borrow(), b"3"));
            assert_eq!(state.index(), Some(3));
            assert_eq!(
                state
                    .target
                    .winlink,
                None
            );
            assert!(!state.get_window_with_session(core.command_borrow(), b"-3"));
        }

        #[test]
        fn pane_lookup_preserves_base_index_offset_history_id_and_membership() {
            let core = test_core();
            let session = core
                .mux_borrow()
                .with_registry_mut(|registry| insert_session(registry, b"session", 0, 0));
            let link = link_window(core.server_borrow(), session, 0, b"window");
            let other = link_window(core.server_borrow(), session, 1, b"other");
            let (window, panes, other) = core
                .mux_borrow()
                .with_registry(|registry| {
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
                    let other = registry
                        .winlink(other)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    (window, panes, other)
                });
            let mut state = FindState {
                target: ResolvedTarget {
                    window: Some(window),
                    ..ResolvedTarget::ZEROED
                },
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
                assert!(state.get_pane_with_window(core.command_borrow(), name));
                assert_eq!(
                    state
                        .target
                        .pane,
                    Some(pane)
                );
            }
            state
                .target
                .window = Some(other);
            assert!(!state.get_pane_with_window(core.command_borrow(), b"%2"));
            assert_eq!(
                state
                    .target
                    .pane,
                Some(panes[2])
            );
            assert!(!state.get_pane_with_window(core.command_borrow(), b"+0"));
        }

        #[test]
        fn pane_direction_targets_use_geometry_and_wrap_at_the_window_edge() {
            let core = test_core();
            let mux = core.mux_borrow();
            let session = mux.with_registry_mut(|registry| insert_session(registry, b"session", 0, 0));
            let link = link_window(core.server_borrow(), session, 0, b"window");
            let (window, panes) = mux.with_registry(|registry| {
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
                (window, panes)
            });
            for (&key, (x, width)) in panes
                .iter()
                .zip([(0, 20), (21, 20), (42, 38)])
            {
                resize_pane(
                    core.server_borrow(),
                    key,
                    Size {
                        width,
                        height: 24,
                    },
                );
                mux.with_registry_mut(|registry| {
                    registry
                        .pane_mut(key)
                        .unwrap()
                        .set_position(Point {
                            x,
                            y: 0,
                        });
                });
            }
            let mut state = FindState {
                target: ResolvedTarget {
                    window: Some(window),
                    ..ResolvedTarget::ZEROED
                },
                ..FindState::default()
            };
            assert!(state.get_pane_with_window(core.command_borrow(), b"{right-of}"));
            assert_eq!(
                state
                    .target
                    .pane,
                Some(panes[1])
            );
            assert!(state.get_pane_with_window(core.command_borrow(), b"{left-of}"));
            assert_eq!(
                state
                    .target
                    .pane,
                Some(panes[2])
            );
            assert!(!state.get_pane_with_window(core.command_borrow(), b"{up-of}"));
            assert_eq!(
                state
                    .target
                    .pane,
                None
            );
        }
    }

    mod state_operations {
        use super::*;

        #[test]
        fn zero_initialized_state_snapshots_as_zeroed_target() {
            assert_eq!(FindState::default().snapshot(), ResolvedTarget::ZEROED);
        }

        #[test]
        fn snapshots_and_imports_preserve_partial_targets_indices_and_destination_flags() {
            let session = SessionKey::from_parts(1, 1).unwrap();
            let winlink = WinLinkKey::from_parts(2, 1).unwrap();
            let window = WindowKey::from_parts(3, 1).unwrap();
            let pane = PaneKey::from_parts(4, 1).unwrap();
            let flags = FindFlags::from_bits_retain(0x8000_0000) | FindFlags::QUIET | FindFlags::WINDOW_INDEX;
            let mut destination = FindState {
                flags,
                ..FindState::default()
            };

            for mask in [15, 0, 1, 2, 4, 8, 15, 0] {
                for index in [None, Some(i32::MIN), Some(-1), Some(0), Some(7), Some(i32::MAX)] {
                    let expected = ResolvedTarget {
                        session: (mask & 1 != 0).then_some(session),
                        winlink: (mask & 2 != 0).then_some(winlink),
                        window: (mask & 4 != 0).then_some(window),
                        pane: (mask & 8 != 0).then_some(pane),
                        index,
                    };
                    let source = FindState {
                        flags: FindFlags::EXACT_SESSION | FindFlags::EXACT_WINDOW,
                        target: expected,
                    };

                    let snapshot = source.snapshot();
                    assert_eq!(snapshot, expected);
                    destination.import_target(snapshot);
                    assert_eq!(destination.snapshot(), expected);
                    assert_eq!(destination.flags, flags, "import changed destination flags");
                    assert_eq!(source.flags, FindFlags::EXACT_SESSION | FindFlags::EXACT_WINDOW);
                }
            }
        }

        /// Given a zero-initialized target, when read before clearing, then its index is explicitly zero.
        #[test]
        fn empty_and_default_states_keep_the_zero_index() {
            // Given
            let states = [FindState::EMPTY, FindState::default()];

            // When / Then
            for state in states {
                assert!(has_no_identity(&state), "zero-initialized state has an identity");
                assert_eq!(state.index(), Some(0), "zero-initialized index must remain observable");
            }
        }

        /// Given an empty target, when an index is set or removed, then zero remains distinct from no index.
        #[test]
        fn setting_an_index_preserves_zero_and_the_largest_valid_index() {
            // Given
            let mut state = FindState::default();

            for index in [None, Some(0), Some(7), Some(i32::MAX), None] {
                // When
                state.import_target(ResolvedTarget {
                    index,
                    ..state.snapshot()
                });

                // Then
                assert_eq!(state.index(), index, "index changed after setting {index:?}");
                assert!(has_no_identity(&state), "setting an index created a target identity");
            }
        }

        /// Given zero, explicit and unset indices, when copied, then the index follows the source exactly.
        #[test]
        fn copying_preserves_present_and_absent_indices() {
            // Given
            let mut cleared = FindState::default();
            cleared.clear(FindFlags::EXACT_WINDOW);
            let mut indexed = FindState::default();
            indexed.import_target(ResolvedTarget {
                index: Some(7),
                ..ResolvedTarget::ZEROED
            });
            let mut negative = FindState::default();
            negative.import_target(ResolvedTarget {
                index: Some(-7),
                ..ResolvedTarget::ZEROED
            });
            let mut destination = FindState {
                flags: FindFlags::QUIET,
                ..FindState::default()
            };

            for source in [FindState::default(), indexed, negative, cleared] {
                // When
                destination.copy_from(&source);

                // Then
                assert_eq!(destination.index(), source.index(), "copy changed the source index");
                assert_eq!(destination.flags, FindFlags::QUIET, "copy changed destination flags");
            }
        }

        /// Given a current target, when reused for a window-index lookup, then only the index is removed.
        #[test]
        fn current_window_index_targets_leave_the_destination_index_unset() {
            // Given
            let core = crate::command::test_support::test_core();
            let session = core
                .mux_borrow()
                .with_registry_mut(|registry| insert_session(registry, b"current-index", 0, 0));
            let winlink = link_window(core.server_borrow(), session, 7, b"window");
            let mut current = FindState::default();
            core.mux_borrow()
                .with_registry(|registry| current.fill_from_session(registry, session, FindFlags::empty()));
            assert!(current.get_window_with_session(core.command_borrow(), b"7"));

            for flags in [FindFlags::QUIET, FindFlags::QUIET | FindFlags::WINDOW_INDEX] {
                let mut target = FindState::default();
                target.clear(flags);

                // When
                target.use_current(&current);

                // Then
                let expected = if flags.contains(FindFlags::WINDOW_INDEX) {
                    None
                } else {
                    Some(7)
                };
                assert_eq!(target.index(), expected, "current index changed for {flags:?}");
                assert_eq!(target.flags, flags, "current target replaced lookup flags");
                assert_eq!(target.winlink_key(), Some(winlink), "current winlink was not copied");
                assert_eq!(target.pane_key(), current.pane_key(), "current pane was not copied");
            }
        }

        /// Given an index lookup, when a missing or relative index is parsed, then valid indices need no link.
        #[test]
        fn window_index_targets_keep_zero_missing_indices_and_overflow_failures() {
            // Given
            let core = crate::command::test_support::test_core();
            let session = core
                .mux_borrow()
                .with_registry_mut(|registry| insert_session(registry, b"index-target", 0, 0));
            link_window(core.server_borrow(), session, 7, b"current");

            for (name, expected) in [
                (b"0".as_slice(), Some(0)),
                (b"+4", Some(11)),
                (b"2147483647", Some(i32::MAX)),
                (b"+2147483647", None),
                (b"-8", None),
            ] {
                let mut target = FindState::default();
                core.mux_borrow()
                    .with_registry(|registry| {
                        target.fill_from_session(registry, session, FindFlags::WINDOW_INDEX)
                    });

                // When
                let found = target.get_window_with_session(core.command_borrow(), name);

                // Then
                assert_eq!(found, expected.is_some(), "lookup result changed for {name:?}");
                assert_eq!(target.index(), expected, "parsed index changed for {name:?}");
            }
        }

        /// Given a populated target, when cleared, then identities and index reset but requested flags remain.
        #[test]
        fn clearing_removes_all_identities_and_sets_the_unset_index() {
            // Given
            let core = crate::command::test_support::test_core();
            let session = core
                .mux_borrow()
                .with_registry_mut(|registry| insert_session(registry, b"clear", 0, 0));
            let winlink = link_window(core.server_borrow(), session, 7, b"window");
            let mut state = FindState::default();
            core.mux_borrow()
                .with_registry(|registry| state.fill_from_winlink(registry, winlink, FindFlags::EXACT_WINDOW));

            // When
            state.clear(FindFlags::QUIET);

            // Then
            assert!(has_no_identity(&state), "cleared target kept an identity");
            assert_eq!((state.session_key(), state.winlink_key()), (None, None));
            assert_eq!((state.window_key(), state.pane_key()), (None, None));
            assert_eq!(state.index(), None, "clear differs from the zero-initialized default");
            assert_eq!(state.flags, FindFlags::QUIET);
            assert_eq!(FindState::default().index(), Some(0));
        }

        /// Given different target flags, when copying, then identities and index follow the source, not its flags.
        #[test]
        fn copying_keeps_destination_flags_and_source_identities() {
            // Given
            let core = crate::command::test_support::test_core();
            let session = core
                .mux_borrow()
                .with_registry_mut(|registry| insert_session(registry, b"copy", 0, 0));
            let winlink = link_window(core.server_borrow(), session, 7, b"window");
            let mut source = FindState::default();
            core.mux_borrow()
                .with_registry(|registry| source.fill_from_winlink(registry, winlink, FindFlags::EXACT_WINDOW));
            source.import_target(ResolvedTarget {
                index: Some(7),
                ..source.snapshot()
            });
            let mut destination = FindState {
                flags: FindFlags::QUIET,
                ..FindState::default()
            };

            // When
            destination.copy_from(&source);

            // Then
            assert_eq!(destination.flags, FindFlags::QUIET);
            assert_eq!(destination.index(), Some(7));
            assert_eq!(destination.session_key(), source.session_key());
            assert_eq!(destination.winlink_key(), source.winlink_key());
            assert_eq!(destination.window_key(), source.window_key());
            assert_eq!(destination.pane_key(), source.pane_key());
            assert!(!has_no_identity(&destination));
        }
    }

    mod registered_targets {
        use super::*;
        use crate::command::test_support::root::clients::register_test_client_with_session;

        /// Given byte-named objects and a nonzero link index, when resolving a window, then all identities survive.
        #[test]
        fn byte_names_keep_the_session_link_window_and_active_pane() {
            // Given
            let core = crate::command::test_support::test_core();
            let session = core
                .mux_borrow()
                .with_registry_mut(|registry| insert_session(registry, b"session-\xff", 0, 0));
            let link = link_window(core.server_borrow(), session, 7, b"window-\xfe");
            let (window, pane) = core
                .mux_borrow()
                .with_registry(|registry| {
                    let window = registry
                        .winlink(link)
                        .unwrap()
                        .window_key()
                        .unwrap();
                    let pane = registry
                        .window(window)
                        .unwrap()
                        .active_key()
                        .unwrap();
                    (window, pane)
                });
            let mut target = FindState {
                target: ResolvedTarget {
                    session: Some(session),
                    ..ResolvedTarget::ZEROED
                },
                ..FindState::default()
            };

            // When
            assert!(target.get_window_with_session(core.command_borrow(), b"window-\xfe"));
            assert!(target.get_pane_with_window(core.command_borrow(), b"1"));

            // Then
            assert_eq!(target.session_key(), Some(session), "session identity changed");
            assert_eq!(target.winlink_key(), Some(link), "link identity changed");
            assert_eq!(target.window_key(), Some(window), "window identity changed");
            assert_eq!(target.pane_key(), Some(pane), "active pane changed");
            assert_eq!(target.index(), Some(7), "window index changed");
        }

        /// Given a named attached client, when its exact name selects a session, then the client's session wins.
        #[test]
        fn an_attached_byte_named_client_selects_its_session() {
            // Given
            let core = crate::command::test_support::test_core();
            let session = core
                .mux_borrow()
                .with_registry_mut(|registry| insert_session(registry, b"attached", 0, 0));
            let client = register_test_client_with_session(&core, b"client-\xff", session);

            // When / Then
            core.client_borrow()
                .with_registry_and_clients(|models, clients| {
                    let finder = TargetFinder::new(models);
                    assert_eq!(
                        TargetFinder::client_target(clients, b"client-\xff:"),
                        Some(client),
                        "byte client name changed"
                    );
                    assert_eq!(
                        finder
                            .session_target(clients, b"client-\xff", FindFlags::EXACT_SESSION)
                            .ok(),
                        Some(session),
                        "attached client no longer selects its session"
                    );
                });
        }
    }

    mod parts {
        use super::*;

        /// Given empty and populated targets, when borrowed through the registry, then only stored parts resolve.
        #[test]
        fn parts_resolve_through_the_registry() {
            // Given
            let core = crate::command::test_support::test_core();
            let session = core
                .mux_borrow()
                .with_registry_mut(|registry| insert_session(registry, b"parts", 0, 0));
            let winlink = link_window(core.server_borrow(), session, 0, b"window");
            core.mux_borrow()
                .with_registry_mut(|registry| {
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
                            .and_then(|pane| pane.key()),
                        Some(pane)
                    );
                    assert!(
                        target
                            .window_in(registry)
                            .is_none(),
                        "pane selection must not infer its window"
                    );
                    target.import_target(ResolvedTarget {
                        session: Some(session),
                        winlink: Some(winlink),
                        window: Some(window),
                        ..target.snapshot()
                    });
                    assert_eq!(
                        target
                            .session_in(registry)
                            .and_then(|session| session.key()),
                        Some(session)
                    );
                    assert_eq!(
                        target
                            .winlink_in(registry)
                            .and_then(|winlink| winlink.key()),
                        Some(winlink)
                    );
                    assert_eq!(
                        target
                            .window_in(registry)
                            .and_then(|window| window.key()),
                        Some(window)
                    );

                    // Retained storage still resolves after public window identity disappears.
                    registry
                        .window_mut(window)
                        .unwrap()
                        .mark_destroyed();
                    assert!(
                        registry
                            .window(window)
                            .is_none()
                    );
                    assert_eq!(
                        target
                            .window_in(registry)
                            .and_then(|window| window.key()),
                        Some(window)
                    );

                    // A saved key survives removal, but must not resolve to freed storage.
                    assert_eq!(model_registry::unpin_pane(registry, pane), Ok(0));
                    drop(model_registry::remove_pane(registry, pane).unwrap());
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
            let core = crate::command::test_support::test_core();
            let session = core
                .mux_borrow()
                .with_registry_mut(|registry| insert_session(registry, b"copied", 0, 0));
            let winlink = link_window(core.server_borrow(), session, 3, b"window");
            core.mux_borrow()
                .with_registry_mut(|registry| {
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
                    target.import_target(ResolvedTarget {
                        session: Some(session),
                        winlink: Some(winlink),
                        window: Some(window),
                        pane: Some(pane),
                        index: Some(3),
                    });
                    target.flags = FindFlags::QUIET | FindFlags::WINDOW_INDEX;
                    let mut cleared = target;

                    // When
                    cleared.import_target(ResolvedTarget {
                        index: cleared.index(),
                        ..ResolvedTarget::ZEROED
                    });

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
                    assert_eq!(cleared.index(), target.index());
                    assert_eq!(target.session_key(), Some(session));
                    assert_eq!(target.winlink_key(), Some(winlink));
                    assert_eq!(target.window_key(), Some(window));
                    assert_eq!(target.pane_key(), Some(pane));
                });
        }
    }

    mod target_sources {
        use super::*;

        /// Given a complete target, when its pane leaves the window, then validation rejects the stored keys.
        #[test]
        fn validation_rejects_panes_removed_from_the_target_window() {
            // Given
            let core = crate::command::test_support::test_core();
            let mux = core.mux_borrow();
            let session = mux.with_registry_mut(|registry| insert_session(registry, b"validation", 0, 0));
            let winlink = link_window(core.server_borrow(), session, 0, b"window");
            let pane = mux.with_registry(|registry| {
                let window = registry
                    .winlink(winlink)
                    .unwrap()
                    .window_key()
                    .unwrap();
                registry
                    .window(window)
                    .unwrap()
                    .active_key()
                    .unwrap()
            });
            let mut target = FindState::default();
            mux.with_registry(|registry| {
                target.fill_from_winlink_pane(registry, winlink, pane, FindFlags::empty())
            });
            assert!(target.is_valid(core.command_borrow()), "complete target was rejected");

            // When
            mux.with_registry_mut(|registry| {
                model_registry::detach_pane_index(registry, pane);
                model_registry::unpin_pane(registry, pane).unwrap();
                assert!(model_registry::remove_pane(registry, pane).is_some(), "fixture pane was retained");
            });

            // Then
            assert!(!target.is_valid(core.command_borrow()), "removed pane still validated");
            assert!(!FindState::default().is_valid(core.command_borrow()), "empty target validated");
        }

        /// Given a copied target, when its pane is removed, then its identity stays stored but no longer resolves.
        #[test]
        fn copied_targets_do_not_rebind_removed_panes() {
            // Given
            let core = crate::command::test_support::test_core();
            let mux = core.mux_borrow();
            let session = mux.with_registry_mut(|registry| insert_session(registry, b"identity", 0, 0));
            let winlink = link_window(core.server_borrow(), session, 3, b"window");
            let (window, pane) = mux.with_registry(|registry| {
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
                (window, pane)
            });
            let mut state = FindState::default();
            mux.with_registry(|registry| {
                state.fill_from_winlink_pane(registry, winlink, pane, FindFlags::QUIET)
            });
            let copied = state;

            // When
            mux.with_registry_mut(|registry| {
                model_registry::detach_pane_index(registry, pane);
                model_registry::unpin_pane(registry, pane).unwrap();
                assert!(model_registry::remove_pane(registry, pane).is_some(), "fixture pane was retained");
            });

            let mut destination = FindState {
                flags: FindFlags::EXACT_WINDOW | FindFlags::WINDOW_INDEX,
                ..FindState::default()
            };
            destination.copy_from(&copied);
            assert_eq!(destination.pane_key(), Some(pane), "copy discarded the stale pane key");
            assert!(mux.with_registry(|registry| {
                destination
                    .pane_in(registry)
                    .is_none()
            }));
            assert_eq!(destination.index(), Some(3));
            assert_eq!(destination.flags, FindFlags::EXACT_WINDOW | FindFlags::WINDOW_INDEX);
            assert_eq!(
                copied
                    .snapshot()
                    .pane,
                Some(pane),
                "snapshot discarded the stale pane key"
            );

            // Then
            assert_eq!(copied.session_key(), Some(session));
            assert_eq!(copied.winlink_key(), Some(winlink));
            assert_eq!(copied.window_key(), Some(window));
            assert_eq!(copied.pane_key(), Some(pane));
            assert!(
                mux.with_registry(|registry| copied
                    .pane_in(registry)
                    .is_none()),
                "removed pane resolved"
            );
            assert_eq!(copied.index(), Some(3));
            assert_eq!(copied.flags, FindFlags::QUIET);
        }

        /// Delegation replaces the whole target while retaining the requested command policy on failure.
        #[test]
        fn source_delegation_clears_failures_and_preserves_flags() {
            let core = crate::command::test_support::test_core();
            let mux = core.mux_borrow();
            let session = mux.with_registry_mut(|registry| insert_session(registry, b"source", 0, 0));
            let winlink = link_window(core.server_borrow(), session, 7, b"window");
            let mut state = FindState::default();
            mux.with_registry(|registry| state.fill_from_winlink(registry, winlink, FindFlags::QUIET));
            assert_eq!(state.flags, FindFlags::QUIET, "source selection preserves requested flags");
            assert!(!mux.with_registry(|registry| state.fill_from_mouse(
                registry,
                &MouseEvent::default(),
                FindFlags::QUIET
            )));
            assert!(has_no_identity(&state), "failed mouse selection must clear all objects");
            assert_eq!(state.index(), None, "failed mouse selection keeps the unset index");
            assert_eq!(state.flags, FindFlags::QUIET, "failed selection keeps caller flags");
        }
    }

    mod errors {
        use super::*;
        use crate::command::queue::cmdq_next;
        use crate::command::test_support::finish_loading;
        use crate::command::test_support::root::clients::register_test_client_with_session;
        use crate::kernel::error::{Code, Message};

        /// Given a current session, when session, window or pane lookup fails, then diagnostics retain raw bytes.
        #[test]
        fn named_parts_report_bytes() {
            crate::command::test_support::run_role(|| async {
                // Given
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let definition = crate::config::options::OptionDef::find(b"message-limit").unwrap();
                let mux = core.mux_borrow();
                {
                    let mut options = mux
                        .globals()
                        .global_options()
                        .borrow_mut();
                    options.set_default(definition, None);
                    options.set_number(b"message-limit", 100);
                }
                let session = mux.with_registry_mut(|registry| insert_session(registry, b"live", 0, 0));
                link_window(core.server_borrow(), session, 0, b"window");
                let current = mux.with_registry(|registry| {
                    let mut current = FindState {
                        target: ResolvedTarget {
                            session: Some(session),
                            ..ResolvedTarget::ZEROED
                        },
                        ..FindState::default()
                    };
                    registry
                        .targets()
                        .use_session_current(&mut current.target);
                    current
                });
                let item = core
                    .client_borrow()
                    .admission()
                    .append(None, crate::command::test_support::empty_command(core.client_borrow()));

                for (target, expected) in [
                    (b"missing".as_slice(), b"message: can't find session: missing".as_slice()),
                    (b"missing-\xff".as_slice(), b"message: can't find session: missing-\xff"),
                    (b"live:missing".as_slice(), b"message: can't find window: missing"),
                    (b"live:missing-\xfe".as_slice(), b"message: can't find window: missing-\xfe"),
                    (b"live:window.\xff".as_slice(), b"message: can't find pane: \xff"),
                ] {
                    // When
                    let result = find_target_bytes(
                        core.command_borrow(),
                        item,
                        current,
                        Some(target),
                        TargetKind::Session,
                        FindFlags::empty(),
                    );

                    // Then
                    assert!(result.is_err(), "missing target unexpectedly resolved");
                    let error = result
                        .err()
                        .unwrap();
                    assert_eq!(
                        error.message(),
                        expected
                            .strip_prefix(b"message: ")
                            .unwrap()
                    );
                    let messages = core
                        .ui_borrow()
                        .message_log()
                        .newest_first();
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        expected,
                        "diagnostic bytes changed"
                    );
                }
                // When / Then: draining the callback releases the test's queue item.
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// A live queue item with optional current targets and the real server-message sink.
        fn with_lookup(live: bool, test: impl FnOnce(&CommandFixture, QueueItemId, FindState)) {
            crate::command::test_support::run_role(|| async {
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let mux = core.mux_borrow();
                let options = mux
                    .globals()
                    .global_options();
                options
                    .borrow_mut()
                    .set_default(crate::config::options::OptionDef::find(b"message-limit").unwrap(), None);
                let mut current = FindState::default();
                if live {
                    let session = mux.with_registry_mut(|registry| insert_session(registry, b"live", 0, 0));
                    link_window(core.server_borrow(), session, 0, b"window");
                    mux.with_registry(|registry| {
                        current.fill_from_session(registry, session, FindFlags::empty())
                    });
                }
                let item = core
                    .client_borrow()
                    .admission()
                    .append(None, crate::command::test_support::empty_command(core.client_borrow()));
                test(core, item, current);
                assert_eq!(cmdq_next(core.command_borrow(), None, &mut driver.io_context()), 1);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }

        /// Given a live current target, when special targets fail, then the original report is emitted once.
        #[test]
        fn special_targets_report_once() {
            with_lookup(true, |core, item, current| {
                let ui = core.ui_borrow();
                for (target, flags, expected) in [
                    (b"~".as_slice(), FindFlags::empty(), b"message: no marked target".as_slice()),
                    (b"=".as_slice(), FindFlags::empty(), b"message: no mouse target".as_slice()),
                    (
                        b"live:window.1".as_slice(),
                        FindFlags::WINDOW_INDEX,
                        b"message: can't specify pane here".as_slice(),
                    ),
                    (b"@".as_slice(), FindFlags::QUIET, b"message: no current client".as_slice()),
                    (b"{active}".as_slice(), FindFlags::QUIET, b"message: no current client".as_slice()),
                    (b"{current}".as_slice(), FindFlags::QUIET, b"message: no current client".as_slice()),
                ] {
                    // Given
                    let before = ui
                        .message_log()
                        .newest_first()
                        .len();
                    // When
                    let result = find_target_bytes(
                        core.command_borrow(),
                        item,
                        current,
                        Some(target),
                        TargetKind::Pane,
                        flags,
                    );
                    // Then
                    assert!(result.is_err(), "target {target:?} unexpectedly resolved");
                    let error = result
                        .err()
                        .unwrap();
                    assert_eq!(
                        error.message(),
                        expected
                            .strip_prefix(b"message: ")
                            .unwrap()
                    );
                    let messages = ui
                        .message_log()
                        .newest_first();
                    assert_eq!(messages.len(), before + 1, "target {target:?} report count");
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        expected,
                        "target {target:?}"
                    );
                }
            });
        }

        /// Given failing lookups, when quiet or allowed to fail, then reports are suppressed without losing state.
        #[test]
        fn quiet_keeps_partial_state() {
            with_lookup(true, |core, item, current| {
                for (target, extra) in [
                    (b"missing".as_slice(), FindFlags::empty()),
                    (b"live:missing".as_slice(), FindFlags::empty()),
                    (b"live:window.missing".as_slice(), FindFlags::empty()),
                    (b"~".as_slice(), FindFlags::empty()),
                    (b"=".as_slice(), FindFlags::empty()),
                    (b"live:window.1".as_slice(), FindFlags::WINDOW_INDEX),
                ] {
                    // When / Then
                    let quiet = find_target_bytes(
                        core.command_borrow(),
                        item,
                        current,
                        Some(target),
                        TargetKind::Session,
                        extra | FindFlags::QUIET,
                    );
                    assert!(quiet.is_err(), "quiet lookup {target:?}");
                    let allowed = find_target_bytes(
                        core.command_borrow(),
                        item,
                        current,
                        Some(target),
                        TargetKind::Session,
                        extra | FindFlags::CAN_FAIL,
                    );
                    assert!(allowed.is_ok(), "allowed failure {target:?}");
                }
                let state = find_target_bytes(
                    core.command_borrow(),
                    item,
                    current,
                    Some(b"live:window.missing"),
                    TargetKind::Pane,
                    FindFlags::CAN_FAIL,
                )
                .unwrap();
                assert_eq!(state.session_key(), current.session_key());
                assert_eq!(state.window_key(), current.window_key());
                assert_eq!(state.winlink_key(), current.winlink_key());
                assert_eq!(state.index(), Some(0));
                assert_eq!(state.pane_key(), None);
                let ui = core.ui_borrow();
                assert!(
                    ui.message_log()
                        .newest_first()
                        .is_empty()
                );
            });
        }

        /// Given no current target, when a lookup fails, then quiet and allowed failures keep their distinct results.
        #[test]
        fn absent_current_respects_flags() {
            with_lookup(false, |core, item, current| {
                let ui = core.ui_borrow();
                // When / Then
                let quiet = find_target_bytes(
                    core.command_borrow(),
                    item,
                    current,
                    None,
                    TargetKind::Pane,
                    FindFlags::QUIET,
                );
                assert!(quiet.is_err());
                let state = find_target_bytes(
                    core.command_borrow(),
                    item,
                    current,
                    None,
                    TargetKind::Pane,
                    FindFlags::CAN_FAIL,
                )
                .unwrap();
                assert!(has_no_identity(&state));
                assert_eq!(state.index(), None);
                assert!(
                    ui.message_log()
                        .newest_first()
                        .is_empty()
                );
                let result = find_target_bytes(
                    core.command_borrow(),
                    item,
                    current,
                    None,
                    TargetKind::Pane,
                    FindFlags::empty(),
                );
                assert!(result.is_err());
                let error = result
                    .err()
                    .unwrap();
                assert!(matches!(error.code(), Code::Command(CommandError::TargetCurrentUnavailable)));
                let messages = ui
                    .message_log()
                    .newest_first();
                assert_eq!(messages.len(), 1);
                assert_eq!(
                    messages[0]
                        .text
                        .as_slice(),
                    b"message: no current target"
                );
            });
        }

        /// Given no attached client, when names or the current client fail, then quiet, colon and NUL rules survive.
        #[test]
        fn client_messages_keep_bytes() {
            with_lookup(false, |core, item, _| {
                let ui = core.ui_borrow();
                for (target, expected) in [
                    (
                        Some(b"missing-\xff:\0ignored".as_slice()),
                        b"message: can't find client: missing-\xff".as_slice(),
                    ),
                    (None, b"message: no current client".as_slice()),
                ] {
                    // Given
                    let before = ui
                        .message_log()
                        .newest_first()
                        .len();
                    // When / Then
                    let error = find_client(core.command_borrow(), item, target, true).unwrap_err();
                    assert_eq!(
                        error.message(),
                        expected
                            .strip_prefix(b"message: ")
                            .unwrap()
                    );
                    assert_eq!(
                        ui.message_log()
                            .newest_first()
                            .len(),
                        before
                    );
                    let error = find_client(core.command_borrow(), item, target, false).unwrap_err();
                    assert_eq!(
                        error.message(),
                        expected
                            .strip_prefix(b"message: ")
                            .unwrap()
                    );
                    let messages = ui
                        .message_log()
                        .newest_first();
                    assert_eq!(messages.len(), before + 1);
                    assert_eq!(
                        messages[0]
                            .text
                            .as_slice(),
                        expected
                    );
                }
            });
        }

        /// Given an attached client, when its name or current client is resolved, then the live key is returned.
        #[test]
        fn attached_client_returns_key() {
            with_lookup(true, |core, item, current| {
                // Given
                let client = register_test_client_with_session(
                    core,
                    b"client-\xff",
                    current
                        .session_key()
                        .unwrap(),
                );
                for target in [Some(b"client-\xff:".as_slice()), None] {
                    // When / Then
                    assert_eq!(find_client(core.command_borrow(), item, target, false).unwrap(), client);
                }
                let ui = core.ui_borrow();
                assert!(
                    ui.message_log()
                        .newest_first()
                        .is_empty()
                );
            });
        }

        /// Given a client attached to a session other than the queued current target, when the active-client
        /// targets resolve, then every kind carries the client's session alongside its link, window and pane.
        #[test]
        fn active_client_targets_carry_the_client_session() {
            crate::command::test_support::run_role(|| async {
                // Given
                let owner = crate::command::test_support::test_core();
                let root = owner.shared_state();
                let core = root.as_ref();
                let mut driver = crate::command::test_support::IoFixture::start(owner).unwrap();
                finish_loading(core.command_borrow(), &mut driver.io_context());
                let mux = core.mux_borrow();
                let queued = mux.with_registry_mut(|registry| insert_session(registry, b"queued", 0, 0));
                link_window(core.server_borrow(), queued, 0, b"queued-window");
                let mut current = FindState::default();
                mux.with_registry(|registry| current.fill_from_session(registry, queued, FindFlags::empty()));
                let attached = mux.with_registry_mut(|registry| insert_session(registry, b"attached", 0, 0));
                let link = link_window(core.server_borrow(), attached, 3, b"attached-window");
                let client = register_test_client_with_session(core, b"client", attached);
                let item = core
                    .client_borrow()
                    .admission()
                    .append(Some(client), crate::command::test_support::empty_command(core.client_borrow()));

                for target in [b"@".as_slice(), b"{active}", b"{current}"] {
                    for kind in [TargetKind::Session, TargetKind::Window, TargetKind::Pane] {
                        // When
                        let state = find_target_bytes(
                            core.command_borrow(),
                            item,
                            current,
                            Some(target),
                            kind,
                            FindFlags::empty(),
                        )
                        .unwrap();

                        // Then
                        assert_eq!(state.session_key(), Some(attached), "{target:?} {kind:?} session");
                        assert_eq!(state.winlink_key(), Some(link), "{target:?} {kind:?} link");
                        assert!(
                            state
                                .pane_key()
                                .is_some(),
                            "{target:?} {kind:?} pane"
                        );
                        assert!(state.is_valid(core.command_borrow()), "{target:?} {kind:?} complete target");
                    }
                }
                // When / Then: draining the callback releases the client's queue item.
                assert_eq!(cmdq_next(core.command_borrow(), Some(client), &mut driver.io_context()), 1);
                driver
                    .shutdown()
                    .await
                    .unwrap();
            })
            .unwrap();
        }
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

    mod copy_snapshots {
        use super::*;
        use crate::command::test_support::root::clients::session;
        use crate::kernel::key_event::KeyEvent;
        use crate::queue::{QueueState, QueueStateFlags};

        fn live_targets(core: &CommandFixture) -> [FindState; 2] {
            let (window, first, second) = crate::command::test_support::root::split_window(core, 80, 24);
            let session = session(core, b"queue-state-copy");
            let link = crate::server::session_links::attach(core.server_borrow(), session, window, 7).unwrap();
            [first, second].map(|pane| {
                let mut target = FindState::default();
                core.mux_borrow()
                    .with_registry(|registry| {
                        target.fill_from_winlink_pane(registry, link, pane, FindFlags::QUIET)
                    });
                assert!(target.is_valid(core.command_borrow()));
                target
            })
        }

        #[test]
        fn copying_revalidates_current_and_an_invalid_override_does_not_fall_back() {
            let core = crate::command::test_support::test_core();
            let [current, _] = live_targets(&core);
            let flags = QueueStateFlags::REPEAT;
            let state = core
                .mux_borrow()
                .with_registry(|registry| QueueState::new(current.live_snapshot(registry), None, flags));
            let invalid = FindState::from_target(
                ResolvedTarget {
                    index: Some(23),
                    ..ResolvedTarget::ZEROED
                },
                FindFlags::QUIET,
            );
            let overridden = core
                .mux_borrow()
                .with_registry(|registry| state.copy(invalid.live_snapshot(registry)));
            let overridden_current =
                FindState::from_target(overridden.current_target(), overridden.current_flags());
            assert!(has_no_identity(&overridden_current));
            assert_eq!(overridden_current.index(), None);
            assert_eq!(overridden_current.flags(), FindFlags::empty());

            // The stored keys cannot resolve in an empty root; copying must validate again.
            let empty_core = crate::command::test_support::test_core();
            assert!(!current.is_valid(empty_core.command_borrow()));
            let copied = empty_core
                .mux_borrow()
                .with_registry(|registry| {
                    let current = state.current_target();
                    state.copy(
                        registry
                            .target_is_live(&current)
                            .then_some(current),
                    )
                });
            let new = empty_core
                .mux_borrow()
                .with_registry(|registry| QueueState::new(current.live_snapshot(registry), None, flags));
            for cleared in [&copied, &new] {
                let current = FindState::from_target(cleared.current_target(), cleared.current_flags());
                assert!(has_no_identity(&current));
                assert_eq!(current.index(), None);
                assert_eq!(current.flags(), FindFlags::empty());
                assert_eq!(cleared.flags(), flags);
                assert_eq!(*cleared.event(), KeyEvent::default());
                assert!(
                    cleared
                        .formats()
                        .is_empty()
                );
            }
            assert_eq!(state.current_target(), current.snapshot());
        }
    }
}
