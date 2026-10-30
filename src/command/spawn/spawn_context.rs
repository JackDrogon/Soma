use std::io;
use std::mem;
use std::os::fd::OwnedFd;
use std::rc::Rc;

use bstr::BString;
use rustix::process::{chdir, getcwd};
use rustix::pty::ptsname;
use rustix::termios::{Termios, Winsize};
use smallvec::SmallVec;

use crate::client::server_client_get_cwd;
use crate::command::CommandBorrow;
use crate::command::queue::queues::CommandQueues;
use crate::config::options::OptionOwner;
use crate::events::payload::window_notifications::{
    SpawnPaneCreatedFacts, prepare_spawn_layout_changed, prepare_spawn_pane_created,
    prepare_spawn_window_created, prepare_spawn_window_linked, prepare_spawn_window_unlinked,
};
use crate::format::FormatTree;
use crate::kernel::client_flags::ClientFlags;
use crate::kernel::environment::Environment;
use crate::kernel::error::{Error, MuxError, Result, WinLinkIndexFormat};
use crate::kernel::model_key::{ClientKey, LayoutNodeKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::kernel::pane_id::PaneId;
use crate::kernel::queue_item::QueueItemId;
use crate::mux::MuxBorrow;
use crate::mux::options::OptionViews;
use crate::mux::session::Session;
use crate::server::pane_create::add_pane;
use crate::server::{ServerActions, session_groups, session_links};

use crate::mux::window::{Pane, WinLink};
use crate::process::{ChildExec, PreparedExec};
use crate::process::{ExecSignalState, PreparedArgv, PreparedEnvironment, PreparedShellArgv0, PwdMode};
use crate::process::{PaneProcess, PaneSpawnData, fork_pane_pty};
use crate::ui::redraw::WindowBorder;

use crate::server::window_resizes::default_window_size;

use crate::server::layout_fix::{self, resize_pane};

use crate::emulator::screen::ScreenMode;
use crate::mux::spawn::SpawnFlags;
use crate::platform::command_words::cmd_stringify_words;
use crate::platform::environment::log_environment;
use crate::platform::log::{LogBytes, log_argv_bytes};
use crate::platform::shell::checkshell;
use crate::text::c_string_bytes;

/// Owned inputs and non-owning model keys for creating or respawning a window/pane.
/// Mirrors `struct spawn_context`; argv, cwd, name, and environment preserve byte
/// ownership, while keys must be validated against the same role root before use.
/// Layout cells belong exclusively to the target window's tree; this context itself
/// holds no keep-alive pins, and spawning may consume its argv or update target keys/flags.
#[derive(Default)]
pub struct SpawnContext {
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    pane: Option<PaneKey>,
    layout_cell: Option<LayoutNodeKey>,
    name: Option<BString>,
    argv: Vec<BString>,
    environment: Environment,
    index: Option<i32>,
    cwd: Option<BString>,
    flags: SpawnFlags,
}

impl SpawnContext {
    /// Returns the spawn policy selected for this request.
    pub(crate) fn flags(&self) -> SpawnFlags {
        self.flags
    }

    /// Borrows the requested working directory before respawn snapshots it.
    pub(crate) fn cwd(&self) -> &Option<BString> {
        &self.cwd
    }

    /// Borrows the environment for inherited spawn overrides.
    pub(crate) fn environment_mut(&mut self) -> &mut Environment {
        &mut self.environment
    }

    /// Transfers owned environment overrides without copying or reinterpreting entries.
    pub(crate) fn set_environment(&mut self, environment: Environment) {
        self.environment = environment;
    }

    /// Transfers the requested raw argument words without copying or filtering them.
    pub(crate) fn set_argv(&mut self, argv: Vec<BString>) {
        self.argv = argv;
    }

    /// Transfers the requested arguments, leaving an empty argument list.
    pub(crate) fn take_argv(&mut self) -> Vec<BString> {
        mem::take(&mut self.argv)
    }

    /// Transfers the requested environment, leaving an empty environment.
    pub(crate) fn take_environment(&mut self) -> Environment {
        mem::take(&mut self.environment)
    }

    /// Starts an empty request with the registered session's key, without retaining its owner.
    /// Missing or unregistered session inputs leave the session target unset.
    pub(crate) fn new(session: Option<&Session>) -> Self {
        let mut context = Self::default();
        context.set_session(session);
        context
    }

    /// Records placement in the target window's layout tree; `None` requests initial layout setup.
    pub(crate) fn set_layout_cell(&mut self, cell: Option<LayoutNodeKey>) {
        self.layout_cell = cell;
    }

    /// Transfers an explicit window name into the request; `None` leaves naming to spawn defaults.
    pub(crate) fn set_name(&mut self, name: Option<BString>) {
        self.name = name;
    }

    /// Records the requested window index; `None` requests automatic placement at spawn time.
    pub(crate) fn set_index(&mut self, index: Option<i32>) {
        self.index = index;
    }

    /// Transfers raw cwd bytes into the request; absent cwd uses the existing spawn inheritance rules.
    pub(crate) fn set_cwd(&mut self, cwd: Option<BString>) {
        self.cwd = cwd;
    }

    /// Replaces the complete spawn policy before creation/respawn consumes the request.
    pub(crate) fn set_flags(&mut self, flags: SpawnFlags) {
        self.flags = flags;
    }

    /// Adds spawn policies without discarding flags selected by earlier request preparation.
    pub(crate) fn insert_flags(&mut self, flags: SpawnFlags) {
        self.flags
            .insert(flags);
    }

    /// Applies environment words in request order, including unset entries.
    /// Mirrors `spawn_context` environment setup; later values replace earlier ones.
    pub(crate) fn add_environment<'a>(&mut self, words: impl IntoIterator<Item = &'a [u8]>) {
        for word in words {
            self.environment
                .put(word, false);
        }
    }

    /// Replaces owned argv with raw words in request order, preserving empty words.
    /// `reservation` is the producer's original slot count before absent values are skipped.
    /// Spawning later chooses the default command or moves these words into the pane.
    pub(crate) fn set_arguments<'a>(&mut self, reservation: usize, words: impl IntoIterator<Item = &'a [u8]>) {
        self.argv
            .clear();
        self.argv
            .reserve(reservation);
        for word in words {
            self.argv
                .push(BString::from(word));
        }
    }

    /// Records the spawning session's key without extending its lifetime.
    /// `None` or an unregistered session clears the target; spawning requires it to be live.
    pub fn set_session(&mut self, session: Option<&Session>) {
        self.session = session.and_then(Session::key);
    }

    /// Records the supplied non-owning session key without resolving or retaining it.
    pub(crate) fn set_session_key(&mut self, session: Option<SessionKey>) {
        self.session = session;
    }

    /// Records the spawning winlink's key without retaining the link or its window.
    /// `None` or an unregistered link clears the target; pane spawn/respawn requires a live link.
    pub fn set_winlink(&mut self, winlink: Option<&WinLink>) {
        self.winlink = winlink.and_then(WinLink::key);
    }

    /// Records the supplied non-owning link key without resolving or retaining it.
    pub(crate) fn set_winlink_key(&mut self, winlink: Option<WinLinkKey>) {
        self.winlink = winlink;
    }

    /// Records the pane key used for respawn or relative placement without retaining it.
    /// `None` or an unregistered pane clears the target; required targets are revalidated before use.
    pub fn set_pane(&mut self, pane: Option<&Pane>) {
        self.pane = pane.and_then(Pane::key);
    }

    /// Records the supplied non-owning pane key without resolving or retaining it.
    pub(crate) fn set_pane_key(&mut self, pane: Option<PaneKey>) {
        self.pane = pane;
    }

    /// The nonowning session identity; callers validate it in the spawning role's registry.
    pub(crate) fn session_key(&self) -> Option<SessionKey> {
        self.session
    }

    /// The nonowning link identity for pane placement or respawn, without a liveness check.
    pub(crate) fn winlink_key(&self) -> Option<WinLinkKey> {
        self.winlink
    }

    /// The nonowning pane identity used for relative placement or respawn, without retaining its owner.
    pub(crate) fn pane_key(&self) -> Option<PaneKey> {
        self.pane
    }

    /// Commits `spawn_pane()`'s command/cwd choices into the exclusively borrowed process companion.
    /// A supplied default command wins (empty means shell-only); otherwise nonempty
    /// request argv transfers ownership, preserving old argv on an empty respawn.
    /// Default-command and cwd bytes stop at NUL; absent cwd preserves the pane's old path.
    fn apply_command(&mut self, pane: &mut PaneProcess, default_command: Option<BString>, cwd: Option<BString>) {
        if let Some(mut command) = default_command {
            let command_length = c_string_bytes(&command).len();
            command.truncate(command_length);
            let argv = if command.is_empty() { Vec::new() } else { vec![command] };
            pane.set_argv(argv);
        } else if !self
            .argv
            .is_empty()
        {
            pane.set_argv(mem::take(&mut self.argv));
        }
        if let Some(mut cwd) = cwd {
            let cwd_length = c_string_bytes(&cwd).len();
            cwd.truncate(cwd_length);
            pane.set_cwd(cwd);
        }
    }

    /// Composes the child identity, request overrides and client PATH at the spawn environment stage.
    /// The caller supplies the live session and the public ID sampled after applying the command;
    /// every model borrow ends before client PATH lookup, and absent PATH uses the fixed default.
    ///
    /// # Panics
    /// Panics if the session is unregistered, a required cell is borrowed, or model access is nested
    /// in debug builds. Terminal configuration must satisfy `child_environment()`'s contract.
    fn prepare_environment(
        &self,
        command: CommandBorrow<'_>,
        session: SessionKey,
        pane_id: PaneId,
        client: Option<ClientKey>,
    ) -> Environment {
        let mux = command.mux();
        let mut child = crate::mux::child_environment(
            mux.globals(),
            mux.mux(),
            Some(session),
            true,
            command
                .server()
                .socket_path(),
        );
        child.copy_from(&self.environment);
        child.set(b"TMUX_PANE", pane_id.to_string(), false);
        inherit_spawn_path(&mut child, command, client);
        if child
            .find(b"PATH")
            .is_none()
        {
            child.set(b"PATH", PATH_DEFPATH.as_bytes(), false);
        }
        child
    }

    /// Logs the request identity before creation or respawn changes its targets.
    /// Port of `spawn_log()`; the spawning session must be registered. Missing optional
    /// pane/winlink targets are represented as absent, with no model mutation.
    fn log(&self, input: MuxBorrow<'_>, from: &str) {
        let name: &[u8] = match &self.name {
            Some(name) => name,
            None => b"none",
        };
        crate::log_debug!("{from}: name={}, flags={:#x}", LogBytes::new(name), self.flags);

        let (session_id, window_index, pane_id) = input.with_registry(|registry| {
            let session_key = self
                .session_key()
                .expect("spawn session is registered");
            let session = registry
                .session(session_key)
                .expect("spawn session is live");
            let winlink = self
                .winlink_key()
                .and_then(|key| registry.winlink(key));
            let pane = self
                .pane_key()
                .and_then(|key| registry.pane(key));
            (
                session
                    .id()
                    .get(),
                winlink.map(WinLink::index),
                pane.map(|pane| {
                    pane.id()
                        .get()
                }),
            )
        });
        let index = self
            .index
            .unwrap_or(-1);
        match (window_index, pane_id) {
            (Some(window_index), Some(pane_id)) => {
                crate::log_debug!("{from}: s=${session_id} wl={} wp0=%{} idx={}", window_index, pane_id, index)
            }
            (Some(window_index), None) => {
                crate::log_debug!("{from}: s=${session_id} wl={} wp0=none idx={}", window_index, index)
            }
            (None, Some(pane_id)) => {
                crate::log_debug!("{from}: s=${session_id} wl=none wp0=%{} idx={}", pane_id, index)
            }
            (None, None) => crate::log_debug!("{from}: s=${session_id} wl=none wp0=none idx={}", index),
        }
    }

    /// Publishes the pane-creation payload only after model and process setup have committed.
    /// Port of `spawn_fire_pane_created()`; requires live session, winlink, pane, and
    /// window identities. Copies command/cwd metadata before firing a re-entrant event.
    fn fire_pane_created(&self, command: CommandBorrow<'_>, pane_key: PaneKey) {
        let winlink_key = self
            .winlink_key()
            .expect("spawn link must be registered");
        let target = command
            .mux()
            .with_registry(|registry| {
                registry
                    .targets()
                    .winlink_pane_target(winlink_key, pane_key)
            });
        let facts = SpawnPaneCreatedFacts {
            session: self
                .session_key()
                .expect("spawn session must be registered"),
            winlink: winlink_key,
            pane: pane_key,
            target,
            empty: self
                .flags
                .contains(SpawnFlags::EMPTY),
            respawn: self
                .flags
                .contains(SpawnFlags::RESPAWN),
        };
        let notification = prepare_spawn_pane_created(command.mux(), facts, |arguments| {
            cmd_stringify_words(
                command
                    .mux()
                    .widths(),
                arguments
                    .iter()
                    .map(|argument| argument.as_slice()),
            )
        });
        crate::server::event_dispatch::fire(command.server(), notification);
    }
}
use crate::platform::{PATH_BSHELL, PATH_DEFPATH};

/// Joins a relative spawn path to the chosen client/session base without normalization.
/// Mirrors `spawn_pane()`'s relative-cwd construction; an empty path yields the base
/// unchanged, and byte ownership is retained until conversion at the process boundary.
pub(super) fn make_absolute_cwd(cwd: BString, base: &[u8]) -> BString {
    let mut absolute = Vec::with_capacity(base.len() + usize::from(!cwd.is_empty()) + cwd.len());
    absolute.extend_from_slice(base);
    if !cwd.is_empty() {
        absolute.push(b'/');
    }
    absolute.extend_from_slice(&cwd);
    BString::from(absolute)
}

/// Owned shell, cwd, and argv snapshot for the fork/exec boundary.
/// Keeps process inputs alive across fork without holding registry references;
/// each value is bounded at its first input NUL.
struct SpawnCommand {
    shell: BString,
    cwd: BString,
    argv: Vec<BString>,
}

impl SpawnCommand {
    /// Copies pane command bytes before model borrows end and fork begins.
    /// Truncates each input at NUL; no process is started.
    fn new(shell: &[u8], cwd: &[u8], arguments: &[BString]) -> Self {
        let mut argv = Vec::with_capacity(arguments.len());
        for argument in arguments {
            argv.push(BString::from(c_string_bytes(argument)));
        }
        Self {
            shell: BString::from(c_string_bytes(shell)),
            cwd: BString::from(c_string_bytes(cwd)),
            argv,
        }
    }
}

/// Copies PATH from an unattached spawning client, matching `spawn_pane()` precedence.
/// Missing clients, attached sessions, or absent PATH leave the environment unchanged;
/// a present unset value becomes tmux's literal `(null)` representation.
pub(super) fn inherit_spawn_path(
    environment: &mut Environment,
    command: CommandBorrow<'_>,
    client_key: Option<ClientKey>,
) {
    let Some(client_key) = client_key else {
        return;
    };
    let path = command
        .clients()
        .with_registry_and_clients(|models, clients| {
            let client = clients.client(client_key)?;
            if clients
                .client_session(models, client_key)
                .is_some()
            {
                return None;
            }
            Some(
                client
                    .environ()
                    .find(b"PATH")?
                    .value(),
            )
        });
    let Some(path) = path else {
        return;
    };
    let value: &[u8] = match &path {
        Some(path) => path,
        None => b"(null)",
    };
    environment.set(b"PATH", value, false);
}

/// Creates or respawns a window; model borrows end before layout, process and notification effects.
/// Port of `spawn_window()`; requires a live context session and, for respawn, a
/// live winlink/window with a pane. Rejects active or close-pending respawns and
/// occupied indexes unless replacement is allowed. New-window failures release
/// the newly created link; respawn retains the first pane. Pane-created precedes
/// window-created and window-linked, followed by group synchronization on success.
/// # Panics
/// Required target models and their process/screen companions must remain registered.
/// # Errors
/// Propagates occupied-index, active/close-pending and pane process-start failures.
pub(crate) fn spawn_window(
    command: CommandBorrow<'_>,
    context: &mut SpawnContext,
    item: Option<QueueItemId>,
    client: Option<ClientKey>,
) -> Result<WinLinkKey> {
    // Step 1: resolve placement or rebuild the retained pane before starting its replacement process.
    let session_key = context
        .session_key()
        .expect("spawn session is registered");
    let is_respawn = context
        .flags
        .contains(SpawnFlags::RESPAWN);
    context.log(command.mux(), "spawn_window");
    let (winlink_key, window_key) = if is_respawn {
        retain_respawn_window_pane(command, context, session_key)?
    } else {
        replace_window_index(command, context, session_key)?;
        create_spawn_window(command, context, session_key, client)?
    };
    let flags = context.flags;

    // Step 2: pane-created runs inside spawn_pane; a failed new window must release its link.
    context
        .flags
        .insert(SpawnFlags::NONOTIFY);
    if let Err(cause) = spawn_pane(command, context, item, client) {
        if !is_respawn {
            crate::server::window_lifecycle::remove_link(command.server(), winlink_key, None);
        }
        return Err(cause);
    }

    // Step 3: naming and selection precede window-created, window-linked, then group synchronization.
    if !is_respawn {
        name_spawn_window(command.mux(), context, window_key);
        WindowBorder::new(command.ui()).set_fill_cells(window_key);
    }
    if !flags.contains(SpawnFlags::DETACHED) {
        let window_index = command
            .mux()
            .with_registry(|registry| {
                registry
                    .winlink(winlink_key)
                    .expect("spawned link is live")
                    .index()
            });
        session_links::select(command.server(), session_key, window_index);
    }
    if !is_respawn {
        crate::server::event_dispatch::fire(
            command.server(),
            prepare_spawn_window_created(command.mux(), window_key),
        );
        crate::server::event_dispatch::fire(
            command.server(),
            prepare_spawn_window_linked(command.mux(), winlink_key),
        );
    }
    session_groups::synchronize_from(command.server(), session_key);
    Ok(winlink_key)
}

/// Checks the retained pane before `spawn_window()` tears down any layout or other panes.
/// Native endpoints must already be closed, unlike C's synchronous close path.
/// # Panics
/// The session, link and nonempty window must remain live.
/// # Errors
/// Active wins over close-pending unless kill permits replacing the process.
fn validate_window_respawn(
    input: MuxBorrow<'_>,
    context: &SpawnContext,
    session_key: SessionKey,
) -> Result<(WindowKey, PaneKey)> {
    let flags = context.flags;
    let winlink_key = context
        .winlink_key()
        .expect("respawn link is registered");
    input.with_registry_and_pane_process(|registry, processes| {
        let winlink = registry
            .winlink(winlink_key)
            .expect("respawn link is live");
        let window_key = winlink
            .window_key()
            .expect("respawn window key");
        let window = registry
            .window(window_key)
            .expect("respawn window is live");
        let session = registry
            .session(session_key)
            .expect("spawn session is live");
        if !flags.contains(SpawnFlags::KILL) && window.has_running_pane(processes) {
            return Err(MuxError::WindowActive {
                session: session
                    .name()
                    .to_owned(),
                index: winlink.index(),
            }
            .into());
        }
        // The first pane is the one respawned and keeps its pipe (C `spawn_window()` respawns `wp0`); every other
        // endpoint must have retired behind the window's close barrier.
        if window
            .pane_keys()
            .enumerate()
            .any(|(index, key)| {
                processes
                    .get(key)
                    .is_some_and(|record| {
                        let io = record.io();
                        io.endpoint()
                            .is_some()
                            || (index > 0
                                && io
                                    .pipe_endpoint()
                                    .is_some())
                    })
            })
        {
            return Err(MuxError::WindowClosePending {
                session: session
                    .name()
                    .to_owned(),
                index: winlink.index(),
            }
            .into());
        }
        Ok((
            window_key,
            window
                .pane_keys()
                .next()
                .expect("respawn window has a pane"),
        ))
    })
}

/// Retains the first pane while replacing its window's pane set, port of `spawn_window()`.
/// Layout removal precedes other-pane destruction; resize and active selection follow restoration.
/// # Panics
/// The validated window and retained pane must remain live through synchronous effects.
/// # Errors
/// Propagates active/close-pending validation before changing the context or model.
fn retain_respawn_window_pane(
    command: CommandBorrow<'_>,
    context: &mut SpawnContext,
    session_key: SessionKey,
) -> Result<(WinLinkKey, WindowKey)> {
    let winlink_key = context
        .winlink_key()
        .expect("respawn link is registered");
    let (window_key, retained_key) = validate_window_respawn(command.mux(), context, session_key)?;
    context.pane = Some(retained_key);
    let detached_panes = command
        .mux()
        .with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("respawn window is live");
            window.take_first_pane();
            window.remove_layout(false)
        });
    crate::mux::layout::LayoutTree::clear_pane_cells(command.mux(), &detached_panes);
    crate::server::window_lifecycle::destroy_panes(command.server(), window_key);
    let size = command
        .mux()
        .with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("respawn window is live");
            window.restore_first_pane(retained_key);
            window.size()
        });
    resize_pane(command.server(), retained_key, size);
    layout_fix::init(command.server(), window_key, retained_key);
    command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("respawn window is live")
                .set_active(None)
        });
    crate::server::pane_selection::set_active_pane(command.server(), window_key, retained_key, false);
    Ok((winlink_key, window_key))
}

/// Removes an occupied explicit index only when kill is allowed, port of `spawn_window()`.
/// Unlinked fires before history/link removal; replacing current clears detached on the request.
/// # Panics
/// The context session and any indexed link must be live.
/// # Errors
/// Returns the original index-in-use error without changing the old link.
fn replace_window_index(
    command: CommandBorrow<'_>,
    context: &mut SpawnContext,
    session_key: SessionKey,
) -> Result<()> {
    let Some(index) = context.index else {
        return Ok(());
    };
    let old_link = command
        .mux()
        .with_registry(|registry| {
            registry
                .session(session_key)
                .expect("spawn session is live")
                .winlink_at_index(index)
        });
    let Some(link) = old_link else {
        return Ok(());
    };
    if !context
        .flags
        .contains(SpawnFlags::KILL)
    {
        return Err(MuxError::WinLinkIndexInUse {
            index,
            format: WinLinkIndexFormat::Sentence,
        }
        .into());
    }
    command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .winlink_mut(link)
                .expect("unlinked winlink is live")
                .clear_alerts();
        });
    crate::server::event_dispatch::fire(command.server(), prepare_spawn_window_unlinked(command.mux(), link));
    command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .remove_history(session_key, link)
        });
    crate::server::window_lifecycle::remove_link(command.server(), link, None);
    let was_current = command
        .mux()
        .with_registry_mut(|registry| {
            let session = registry
                .session_mut(session_key)
                .expect("spawn session is live");
            if session.current_key() != Some(link) {
                return false;
            }
            session.assign_current(None);
            true
        });
    if was_current {
        context
            .flags
            .remove(SpawnFlags::DETACHED);
    }
    Ok(())
}

/// Allocates the link and window after replacement, port of `spawn_window()`'s new-window phase.
/// Current and latest-client identities are assigned before connecting the window to its link.
/// # Panics
/// The session and newly created window must remain live.
/// # Errors
/// Returns `WinLinkAdd` if no requested/free index can be allocated.
fn create_spawn_window(
    command: CommandBorrow<'_>,
    context: &mut SpawnContext,
    session_key: SessionKey,
    client: Option<ClientKey>,
) -> Result<(WinLinkKey, WindowKey)> {
    let session_owner = OptionOwner::Session(session_key);
    // The registry still encodes next-free searches as -1 minus the base index.
    let index = match context.index {
        Some(index) => index,
        None => {
            (-1 - command
                .formats()
                .options(session_owner)
                .number(b"base-index")) as i32
        }
    };
    context.winlink = command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .add_winlink(session_key, index)
        });
    let Some(winlink_key) = context.winlink_key() else {
        return Err(MuxError::WinLinkAdd {
            index,
        }
        .into());
    };
    let size = default_window_size(command.server(), client, session_key, None, None);
    let window_key = crate::server::window_lifecycle::create_window(
        command.server(),
        size.width,
        size.height,
        size.xpixel,
        size.ypixel,
    );
    command
        .mux()
        .with_registry_mut(|registry| {
            let session = registry
                .session_mut(session_key)
                .expect("spawn session is live");
            if session
                .current_key()
                .is_none()
            {
                session.set_current_key(Some(winlink_key));
            }
            registry
                .window_mut(window_key)
                .expect("new window is live")
                .set_latest_client(client);
        });
    crate::server::window_lifecycle::set_link_window(command.server(), winlink_key, window_key);
    Ok((winlink_key, window_key))
}

/// Chooses the new window's explicit or default name after pane-created, port of `spawn_window()`.
/// Explicit names disable automatic rename; fill-cell setup remains the caller's next phase.
/// # Panics
/// The spawned window must be live.
fn name_spawn_window(input: MuxBorrow<'_>, context: &SpawnContext, window_key: WindowKey) {
    if let Some(name) = &context.name {
        input.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("spawned window is live");
            let _ = window.rename(name.clone());
            window
                .options_mut()
                .set_number(b"automatic-rename", 0);
        });
    } else {
        let name = crate::mux::window::Windows::default_name(input, window_key);
        let _ = input.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("spawned window is live")
                .rename(name)
        });
    }
}

/// Creates or respawns a pane, returning its identity only after process and layout setup completes.
/// Port of `spawn_pane()`; session/winlink/window and any respawn or placement keys
/// must be live, and placement cells belong to that window. Rejects invalid modal
/// requests and active/close-pending respawns before teardown. Prepares command,
/// cwd, environment, and layout, starts the process (or an empty pane), installs
/// its parser, then fires pane-created before selection and optional layout-changed.
/// Fork/PTY errors propagate; a failed new pane is removed, while respawn keeps its identity.
///
/// # Panics
/// Panics if target models or companions are missing, or a respawn parser is still being dispatched.
/// # Errors
/// Returns modal, active/close-pending or process-start errors at their original C phases.
pub(crate) fn spawn_pane(
    command: CommandBorrow<'_>,
    context: &mut SpawnContext,
    item: Option<QueueItemId>,
    client: Option<ClientKey>,
) -> Result<PaneKey> {
    let flags = context.flags;
    // Step 1: resolve queue/client provenance and reject modal requests before changing a pane.
    let target = resolve_pane_spawn(command, context, item, client)?;

    // Step 2: resolve cwd before teardown; an unspecified respawn cwd preserves the stored path.
    let cwd = resolve_pane_cwd(command, context, item, target.client, target.target_session);
    let history_limit = command
        .formats()
        .options(OptionOwner::Session(target.session))
        .number(b"history-limit") as u32;

    // Step 3: reset an existing pane or allocate its layout before committing command/environment inputs.
    let pane_key = if flags.contains(SpawnFlags::RESPAWN) {
        prepare_respawn_pane(command, context, &target)?
    } else {
        create_spawn_pane(command, context, target.window, history_limit)
    };
    let pane_id = apply_spawn_command(command.mux(), context, &target, pane_key, cwd);
    let mut child = context.prepare_environment(command, target.session, pane_id, target.client);
    if !flags.contains(SpawnFlags::RESPAWN) {
        set_spawn_shell(command.mux(), target.session, pane_key);
    }
    let spawn_command = snapshot_spawn_command(command.mux(), pane_key, &mut child);

    // Step 4: no model borrow crosses fork; install the parser only after restoring the signal mask.
    let descriptor =
        start_pane_process(command, target.session, target.window, pane_key, &spawn_command, &child, flags)?;
    install_spawn_event(command, pane_key, descriptor);

    // Step 5: pane-created observes committed process/layout state, but precedes selection and layout-changed.
    context.fire_pane_created(command, pane_key);
    if flags.contains(SpawnFlags::RESPAWN) {
        return Ok(pane_key);
    }
    select_spawn_pane(command, target.window, pane_key, flags);
    if !flags.contains(SpawnFlags::NONOTIFY) {
        crate::server::event_dispatch::fire(
            command.server(),
            prepare_spawn_layout_changed(command.mux(), target.window),
        );
    }
    Ok(pane_key)
}

/// Resolved model identities and queue/client provenance for one synchronous pane spawn.
/// Owns no pins or borrows; every stage finishes its store access before effects can re-enter.
struct PaneSpawnTarget {
    session: SessionKey,
    window: WindowKey,
    window_index: i32,
    target_session: Option<SessionKey>,
    client: Option<ClientKey>,
}

/// Resolves `spawn_pane()`'s targets and modal guards without mutating models.
/// Queue-item provenance takes precedence over the separately supplied client.
/// # Panics
/// Context identities and an optional queue item must be live.
/// # Errors
/// Rejects non-floating modal requests before an already occupied modal window.
fn resolve_pane_spawn(
    command: CommandBorrow<'_>,
    context: &SpawnContext,
    item: Option<QueueItemId>,
    client: Option<ClientKey>,
) -> Result<PaneSpawnTarget> {
    let flags = context.flags;
    let session_key = context
        .session_key()
        .expect("spawn session is registered");
    let winlink_key = context
        .winlink_key()
        .expect("spawn link is registered");
    let (window_key, window_index, has_modal) = command
        .mux()
        .with_registry(|registry| {
            let winlink = registry
                .winlink(winlink_key)
                .expect("spawn link is live");
            let window_key = winlink
                .window_key()
                .expect("spawn window key");
            let window = registry
                .window(window_key)
                .expect("spawn window is live");
            (
                window_key,
                winlink.index(),
                window
                    .modal_key()
                    .is_some(),
            )
        });
    let (target_session, client_key) = if let Some(item) = item {
        let queue_item = CommandQueues::new(command).item(item);
        (
            queue_item
                .target()
                .session_key(),
            queue_item.client_key(),
        )
    } else {
        (Some(session_key), client)
    };
    context.log(command.mux(), "spawn_pane");
    if flags.contains(SpawnFlags::MODAL) {
        if !flags.contains(SpawnFlags::FLOATING) {
            return Err(MuxError::PaneModalNotFloating.into());
        }
        if has_modal {
            return Err(MuxError::WindowModalOccupied.into());
        }
    }
    Ok(PaneSpawnTarget {
        session: session_key,
        window: window_key,
        window_index,
        target_session,
        client: client_key,
    })
}

/// Resolves cwd at the original pre-teardown point in `spawn_pane()`.
/// Relative and empty paths retain raw client/session base semantics; absent respawn cwd stays absent.
/// # Panics
/// An optional queue item and target session must satisfy the expansion/client-cwd contracts.
fn resolve_pane_cwd(
    command: CommandBorrow<'_>,
    context: &SpawnContext,
    item: Option<QueueItemId>,
    client_key: Option<ClientKey>,
    target_session: Option<SessionKey>,
) -> Option<BString> {
    if let Some(cwd_format) = context
        .cwd
        .as_ref()
    {
        let requested_cwd = if let Some(item) = item {
            FormatTree::with_expanded_cwd(
                command.formats(),
                item,
                client_key,
                target_session,
                cwd_format,
                |cwd| cwd,
            )
        } else {
            cwd_format.clone()
        };
        if requested_cwd.starts_with(b"/") {
            Some(requested_cwd)
        } else {
            let base = server_client_get_cwd(command.clients(), client_key, target_session);
            Some(make_absolute_cwd(requested_cwd, &base))
        }
    } else if !context
        .flags
        .contains(SpawnFlags::RESPAWN)
    {
        Some(server_client_get_cwd(command.clients(), client_key, target_session))
    } else {
        None
    }
}

/// Checks the old process before `spawn_pane()` can reset modes, parser, offsets or control output.
/// # Panics
/// The pane's target session/window must remain live.
/// # Errors
/// Returns active first unless kill is set, then rejects any endpoint still awaiting native close.
fn validate_pane_respawn(
    input: MuxBorrow<'_>,
    target: &PaneSpawnTarget,
    pane_key: PaneKey,
    flags: SpawnFlags,
) -> Result<()> {
    let options = OptionViews::new(input.mux(), input.globals());
    let session_key = target.session;
    let window_key = target.window;
    let window_index = target.window_index;
    // Only the PTY endpoint must have retired: a respawned pane keeps its pipe (C `spawn_pane()`).
    let (has_descriptor, close_pending) = input
        .with_pane_process(pane_key, |record| {
            let pane = record.io();
            (
                pane.descriptor()
                    .is_some(),
                pane.endpoint()
                    .is_some(),
            )
        })
        .unwrap_or((false, false));
    if has_descriptor && !flags.contains(SpawnFlags::KILL) {
        let base = options
            .at(OptionOwner::Window(window_key))
            .number(b"pane-base-index") as u32;
        let pane_index = input
            .with_registry(|registry| {
                registry
                    .window(window_key)
                    .expect("spawn window is live")
                    .pane_index(pane_key, base)
            })
            .unwrap_or(0);
        return Err(input.with_registry(|registry| {
            let session = registry
                .session(session_key)
                .expect("spawn session is live");
            MuxError::PaneActive {
                session: session
                    .name()
                    .to_owned(),
                window_index,
                pane_index,
            }
            .into()
        }));
    }
    if close_pending {
        return Err(input.with_registry(|registry| {
            let session = registry
                .session(session_key)
                .expect("spawn session is live");
            MuxError::PaneClosePending {
                session: session
                    .name()
                    .to_owned(),
                window_index,
                pane_index: 0,
            }
            .into()
        }));
    }
    Ok(())
}

/// Resets respawn state in C `spawn_pane()` order once the old endpoints have closed.
/// Mode teardown precedes screen/parser reset, then control output reset and status-flag removal.
/// # Panics
/// The pane and its companions must be live and its parser must not be dispatched.
/// # Errors
/// Propagates process admission failures before any teardown.
fn prepare_respawn_pane(
    command: CommandBorrow<'_>,
    context: &SpawnContext,
    target: &PaneSpawnTarget,
) -> Result<PaneKey> {
    let pane_key = context
        .pane_key()
        .expect("respawn pane is registered");
    validate_pane_respawn(command.mux(), target, pane_key, context.flags)?;
    crate::server::pane_mode::reset_all(command.server(), pane_key);
    reset_respawn_input(command, pane_key);
    let clients = command
        .clients()
        .with_clients(|clients| {
            let mut control_clients = SmallVec::<[_; 4]>::new();
            for key in clients.client_keys() {
                let client = clients
                    .client(key)
                    .expect("active client is registered");
                if client
                    .flags()
                    .contains(ClientFlags::CONTROL)
                {
                    control_clients.push(key);
                }
            }
            control_clients
        });
    for client in clients {
        crate::control::ControlClients::new(
            command
                .server()
                .control(),
        )
        .context(client)
        .reset_pane(pane_key);
    }
    command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("respawn pane is live")
                .remove_flags(
                    crate::mux::window::PaneFlags::STATUSREADY | crate::mux::window::PaneFlags::STATUSDRAWN,
                );
        });
    Ok(pane_key)
}

/// Adds the pane and assigns its initial/supplied cell, port of `spawn_pane()`'s new-pane phase.
/// Floating and saved zoom cells are committed before command/environment preparation.
/// # Panics
/// The window and placement pane/cell must be live and belong to the same layout tree.
fn create_spawn_pane(
    command: CommandBorrow<'_>,
    context: &SpawnContext,
    window_key: WindowKey,
    history_limit: u32,
) -> PaneKey {
    let flags = context.flags;
    let other = if context
        .layout_cell
        .is_some()
    {
        context.pane_key()
    } else {
        None
    };
    let pane_key = add_pane(command.server(), window_key, other, history_limit, flags);
    if let Some(layout_cell) = context.layout_cell {
        layout_fix::assign_pane(
            command.server(),
            window_key,
            layout_cell,
            pane_key,
            flags.contains(SpawnFlags::ZOOM),
        );
    } else {
        layout_fix::init(command.server(), window_key, pane_key);
    }
    command
        .mux()
        .with_registry_mut(|registry| {
            let cell = registry
                .pane(pane_key)
                .expect("spawn pane is live")
                .layout_cell();
            let window = registry
                .window_mut(window_key)
                .expect("spawn window is live");
            if flags.contains(SpawnFlags::FLOATING) {
                window
                    .layout_mut()
                    .set_floating(cell.expect("pane must have a layout cell"), true);
            }
            let zoomed = window
                .flags()
                .contains(crate::mux::window::WindowFlags::ZOOMED);
            let pane = registry
                .pane_mut(pane_key)
                .expect("spawn pane is live");
            if flags.contains(SpawnFlags::FLOATOVERZOOM) {
                pane.insert_flags(crate::mux::window::PaneFlags::FLOATOVERZOOM);
            }
            if zoomed {
                pane.set_saved_layout_cell(cell);
            }
        });
    pane_key
}

/// Stores command/cwd bytes after pane creation, retaining previous argv on an empty respawn.
/// Port of `spawn_pane()`; window-default-command overrides the session default only for new panes.
/// # Panics
/// The target pane and its process companion must be live.
fn apply_spawn_command(
    input: MuxBorrow<'_>,
    context: &mut SpawnContext,
    target: &PaneSpawnTarget,
    pane_key: PaneKey,
    cwd: Option<BString>,
) -> PaneId {
    let options = OptionViews::new(input.mux(), input.globals());
    let flags = context.flags;
    let window_key = target.window;
    let session_owner = OptionOwner::Session(target.session);
    let default_command = if context
        .argv
        .is_empty()
        && !flags.contains(SpawnFlags::RESPAWN)
    {
        let window_command = options
            .at(OptionOwner::Window(window_key))
            .string(b"window-default-command");
        Some(if window_command.is_empty() {
            options
                .at(session_owner)
                .string(b"default-command")
        } else {
            window_command
        })
    } else {
        None
    };
    input.with_registry_and_pane_process_mut(|registry, processes| {
        let pane = registry
            .pane_mut(pane_key)
            .expect("spawn pane is live");
        let process = processes
            .get_mut(pane_key)
            .expect("spawn pane process is live")
            .process_mut();
        context.apply_command(process, default_command, cwd);
        pane.id()
    })
}

/// Installs the validated default shell only for new panes, port of `spawn_pane()`.
/// Shell bytes are truncated at NUL before the process/environment snapshot.
/// # Panics
/// The newly created pane must have a process companion.
fn set_spawn_shell(input: MuxBorrow<'_>, session_key: SessionKey, pane_key: PaneKey) {
    let options = OptionViews::new(input.mux(), input.globals());
    let session_owner = OptionOwner::Session(session_key);
    let mut shell = options
        .at(session_owner)
        .string(b"default-shell");
    if !checkshell(&shell) {
        shell = BString::from(PATH_BSHELL);
    }
    let shell_length = c_string_bytes(&shell).len();
    shell.truncate(shell_length);
    input
        .with_pane_process_mut(pane_key, |record| {
            record
                .process_mut()
                .set_shell(shell)
        })
        .expect("spawn pane process is live");
}

/// Snapshots command bytes and emits `spawn_pane()` diagnostics after SHELL is added to the child environment.
/// No store borrow survives into fork; command/cwd and environment logging retain their original order.
/// # Panics
/// The process companion must have a stored shell and cwd.
fn snapshot_spawn_command(input: MuxBorrow<'_>, pane_key: PaneKey, child: &mut Environment) -> SpawnCommand {
    let command = input
        .with_pane_process(pane_key, |pane| {
            let pane = pane.process();
            let shell = pane
                .shell()
                .expect("spawned pane has a shell");
            let cwd = pane
                .cwd()
                .expect("spawned pane has a cwd");
            child.set(b"SHELL", shell, false);
            crate::log_debug!("spawn_pane: shell={}", LogBytes::new(shell));
            let command = SpawnCommand::new(shell, cwd, pane.argv());
            if !pane
                .argv()
                .is_empty()
            {
                crate::log_debug!(
                    "spawn_pane: cmd={}",
                    LogBytes::new(&cmd_stringify_words(
                        input.widths(),
                        pane.argv()
                            .iter()
                            .map(|argument| argument.as_slice())
                    ))
                );
            }
            command
        })
        .expect("spawn pane process is live");
    crate::log_debug!(
        "spawn_pane: cwd={}",
        LogBytes::new(
            command
                .cwd
                .as_slice()
        )
    );
    log_argv_bytes(
        command
            .argv
            .iter()
            .map(|argument| argument.as_slice()),
        "spawn_pane",
    );
    log_environment(child, "spawn_pane: environment ");
    command
}

/// Selects a new pane after pane-created, port of `spawn_pane()`'s modal/ordinary selection phase.
/// Modal redraw precedes activation; an existing modal pane suppresses ordinary activation.
/// # Panics
/// The window and newly spawned pane must remain live across redraw and selection.
fn select_spawn_pane(command: CommandBorrow<'_>, window_key: WindowKey, pane_key: PaneKey, flags: SpawnFlags) {
    if flags.contains(SpawnFlags::MODAL) {
        command
            .mux()
            .with_registry_mut(|registry| {
                registry
                    .window_mut(window_key)
                    .expect("spawn window is live")
                    .begin_modal(pane_key)
            });
        crate::mux::window::Windows::new(command.mux()).redraw_active_switch(window_key, pane_key);
        crate::server::pane_selection::set_active_pane(
            command.server(),
            window_key,
            pane_key,
            !flags.contains(SpawnFlags::NONOTIFY),
        );
    } else {
        let should_select = command
            .mux()
            .with_registry(|registry| {
                let window = registry
                    .window(window_key)
                    .expect("spawn window is live");
                (!flags.contains(SpawnFlags::DETACHED)
                    || window
                        .active_key()
                        .is_none())
                    && window
                        .modal_key()
                        .is_none()
            });
        if should_select {
            crate::server::pane_selection::set_active_pane(
                command.server(),
                window_key,
                pane_key,
                !flags.contains(SpawnFlags::NONOTIFY),
            );
        }
    }
}

// Keeps the fork/exec boundary and its owned buffers out of the model/layout flow.
/// Performs the process portion of `spawn_pane()` without a model borrow across fork.
/// Requires registered session/window/pane and command buffers alive until fork
/// completes. Returns the owned PTY master, or `None` for an empty pane. Blocks and
/// restores the signal mask, prepares child inputs before fork, and records pid/TTY
/// only in the parent. May temporarily change process cwd; fork/PTY failures return
/// `SpawnFork` and remove new panes, while a failed TTY-name lookup is fatal.
/// # Panics
/// The registered pane, window, session and screen record must remain available.
/// # Errors
/// Returns `SpawnFork` after original failed-pane cleanup and signal-mask restoration.
fn start_pane_process(
    command: CommandBorrow<'_>,
    session_key: SessionKey,
    window_key: WindowKey,
    pane_key: PaneKey,
    spawn_command: &SpawnCommand,
    child: &Environment,
    flags: SpawnFlags,
) -> Result<Option<OwnedFd>> {
    // Step 1: snapshot terminal/process facts before blocking signals, without retaining model borrows.
    let setup = command
        .mux()
        .with_registry_and_screens(|registry, screens| {
            let pane = registry
                .pane(pane_key)
                .expect("spawn pane is live");
            let window = registry
                .window(window_key)
                .expect("spawn window is live");
            let session = registry
                .session(session_key)
                .expect("spawn session is live");
            let screen = screens
                .get(pane_key)
                .expect("spawn pane screens are live");
            let size = spawn_winsize(screen, window.pixels());
            PaneProcessSetup {
                size,
                session_termios: session
                    .tio()
                    .cloned(),
                pane_id: pane.id(),
                window: window_key,
                pane: pane_key,
                flags,
            }
        });
    let pane_argv: SmallVec<[&[u8]; 4]> = spawn_command
        .argv
        .iter()
        .map(|argument| argument.as_slice())
        .collect();
    // Step 2: keep signals blocked through either empty-pane setup or the complete parent fork path.
    let signal_state = ExecSignalState::block_all();
    let descriptor = if flags.contains(SpawnFlags::EMPTY) {
        initialize_empty_pane(command.mux(), pane_key);
        None
    } else {
        Some(fork_pane_process(command, &setup, spawn_command, &pane_argv, child, signal_state)?)
    };

    // Step 3: clear exited only on success and restore the caller's exact mask before parser installation.
    command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("spawn pane is live")
                .remove_flags(crate::mux::window::PaneFlags::EXITED);
        });
    signal_state.restore_mask();
    Ok(descriptor)
}

/// Owned terminal snapshot and target identities used through the parent's fork completion.
/// No references into a model/store survive the boundary; flags also determine failure cleanup.
struct PaneProcessSetup {
    size: Winsize,
    session_termios: Option<Termios>,
    pane_id: PaneId,
    window: WindowKey,
    pane: PaneKey,
    flags: SpawnFlags,
}

/// Applies C `spawn_pane()`'s no-fork branch while signals are blocked.
/// Clears process identity and configures the empty base screen without opening a PTY.
/// # Panics
/// Pane, process and screen records must remain registered.
fn initialize_empty_pane(input: MuxBorrow<'_>, pane_key: PaneKey) {
    input
        .with_pane_process_mut(pane_key, |record| {
            let process = record.process_mut();
            process.set_pid(0);
            process.set_tty(BString::default());
        })
        .expect("spawn pane process is live");
    input.with_registry_and_screens_mut(|registry, screens| {
        let pane = registry
            .pane_mut(pane_key)
            .expect("spawn pane is live");
        pane.insert_flags(crate::mux::window::PaneFlags::EMPTY);
        let pane = screens
            .get_mut(pane_key)
            .expect("spawn pane screens are live");
        pane.base_mut()
            .remove_mode(ScreenMode::CURSOR);
        pane.base_mut()
            .insert_mode(ScreenMode::CRLF);
    });
}

/// Prepares exec storage, changes cwd, forks, and commits parent process identity in C `spawn_pane()` order.
/// Signals are already blocked; the child only uses prebuilt storage and never returns to this frame.
/// # Panics
/// The pane/process companion must be live; a failed TTY-name lookup is fatal as before.
/// # Errors
/// Returns `SpawnFork` after failed-spawn cleanup and mask restoration, without restoring cwd on that path.
fn fork_pane_process(
    command: CommandBorrow<'_>,
    setup: &PaneProcessSetup,
    spawn_command: &SpawnCommand,
    pane_argv: &[&[u8]],
    child: &Environment,
    signal_state: ExecSignalState,
) -> Result<OwnedFd> {
    let pane_key = setup.pane;
    let shell: &[u8] = &spawn_command.shell;
    // Step 1: prepare argv/environment before chdir so PATH resolution can use the selected directory.
    command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("spawn pane is live")
                .remove_flags(crate::mux::window::PaneFlags::EMPTY);
        });
    let prepared_environment = PreparedEnvironment::prepare(child);
    let prepared_argv0 = if pane_argv.len() <= 1 {
        Some(PreparedShellArgv0::prepare(shell, pane_argv.is_empty()))
    } else {
        None
    };
    let prepared_argv = prepare_spawn_argv(pane_argv, prepared_argv0.as_ref());
    let argv_view = prepared_argv.child_view();
    let key = command
        .formats()
        .options(crate::config::options::OptionOwner::Global)
        .number(b"backspace") as u64;
    let backspace = key.min(0x7f) as u8;
    let directories = SpawnWorkingDirectory::capture(command);
    let actual_cwd = directories.enter(
        spawn_command
            .cwd
            .as_slice(),
    );
    let pwd = match actual_cwd {
        None => PwdMode::Preserve,
        Some(cwd) => PwdMode::Set(cwd),
    };
    let prepared_environment_variant = prepared_environment.variant(pwd);
    let environment_view = prepared_environment_variant.child_view();
    let exec_program = if pane_argv.len() <= 1 { shell } else { pane_argv[0] };
    let prepared_path = PreparedExec::prepare_path_for(exec_program, environment_view);
    let prepared_exec =
        PreparedExec::prepare(argv_view, environment_view, &prepared_path, PATH_BSHELL.as_bytes());
    let pane_spawn_data = PaneSpawnData {
        exec: ChildExec::borrowed(&prepared_exec),
        session_termios: setup
            .session_termios
            .as_ref(),
        backspace,
        signal_state,
    };
    // Step 2: fork only after every child input is prepared; failed forks retain C's cleanup order.
    let forked = fork_pane_pty(setup.size, &pane_spawn_data);
    let (pid, master) = match forked {
        Ok(spawned) => spawned,
        Err(error) => {
            let error = failed_pane_process(command, setup, error);
            signal_state.restore_mask();
            return Err(error);
        }
    };
    // Step 3: publish pid/TTY before restoring cwd; prepared storage drops before the caller unmasks signals.
    let tty_name = ptsname(&master, Vec::new()).unwrap_or_else(|error| crate::fatal!(error, "ptsname failed"));
    let tty = BString::from(tty_name.into_bytes());
    command
        .mux()
        .with_pane_process_mut(pane_key, |pane| {
            let pane = pane.process_mut();
            pane.set_pid(pid);
            pane.set_tty(tty);
        })
        .expect("spawn pane process is live");
    if actual_cwd.is_some() {
        directories.restore();
    }
    Ok(master)
}

/// Builds the terminal-null argv table for C `spawn_pane()`'s login, shell-command or direct-exec branch.
/// The prepared argv owns the command bytes used by the child.
fn prepare_spawn_argv(pane_argv: &[&[u8]], argv0: Option<&PreparedShellArgv0>) -> PreparedArgv {
    let Some(argv0) = argv0 else {
        return PreparedArgv::from_words(pane_argv);
    };
    let argv0 = argv0.as_bytes();
    match pane_argv.first() {
        None => PreparedArgv::from_words(&[argv0]),
        Some(command) => PreparedArgv::from_words(&[argv0, b"-c", command]),
    }
}

/// Saved parent cwd and home fallback for C `spawn_pane()`'s temporary directory change.
/// Restoration is explicit: the failed-fork branch intentionally does not restore the cwd.
struct SpawnWorkingDirectory {
    saved: BString,
    home: Option<BString>,
}

impl SpawnWorkingDirectory {
    /// Samples home before getcwd, retaining C's fixed 4096-byte limit and root fallback.
    fn capture(command: CommandBorrow<'_>) -> Self {
        let clients = command.clients();
        let home = clients
            .home()
            .get()
            .map(|home| BString::from(c_string_bytes(&home)));
        let saved = getcwd(Vec::new())
            .ok()
            .map(|path| path.into_bytes());
        let saved = match saved {
            Some(path) if path.len() < 4096 => BString::from(path),
            _ => BString::from("/"),
        };
        Self {
            home,
            saved,
        }
    }

    /// Tries requested cwd, home, then root; returns the successful spelling for child PWD.
    fn enter<'a>(&'a self, cwd: &'a [u8]) -> Option<&'a [u8]> {
        if chdir(cwd).is_ok() {
            return Some(cwd);
        }
        if self
            .home
            .as_ref()
            .map(|home| home.as_slice())
            .is_some_and(|home| chdir(home).is_ok())
        {
            return self
                .home
                .as_ref()
                .map(|home| home.as_slice());
        }
        if chdir("/").is_ok() { Some(b"/") } else { None }
    }

    /// Restores saved cwd, home, then root only after a successful fork changed directory.
    fn restore(&self) {
        if chdir(
            self.saved
                .as_slice(),
        )
        .is_err()
            && self
                .home
                .as_ref()
                .map(|home| home.as_slice())
                .is_none_or(|home| chdir(home).is_err())
        {
            let _ = chdir("/");
        }
    }
}

/// Marks failed spawn pid before tracing and removes only newly allocated panes, as C `spawn_pane()`.
/// The caller restores the signal mask after cleanup; respawn retains the existing pane identity.
/// # Panics
/// The failed pane's process record must still be registered.
fn failed_pane_process(command: CommandBorrow<'_>, setup: &PaneProcessSetup, error: io::Error) -> Error {
    command
        .mux()
        .with_pane_process_mut(setup.pane, |record| {
            record
                .process_mut()
                .set_pid(-1)
        })
        .expect("spawn pane process is live");
    let error = Error::from(MuxError::SpawnFork {
        source: error,
    });
    if !setup
        .flags
        .contains(SpawnFlags::RESPAWN)
    {
        ServerActions::new(command.server()).remove_pane(setup.pane_id);
        layout_fix::close_pane(command.server(), setup.pane);
        crate::server::pane_selection::remove_pane(command.server(), setup.window, setup.pane);
    }
    error
}

/// Reinitializes respawn input storage, then releases its old parser outside all companion borrows.
/// Preserves the base-screen, output-offset and parser-free boundary before control clients reset.
///
/// # Panics
/// Panics if the respawn screen is missing, its base is with a writer or its parser is dispatched.
fn reset_respawn_input(command: CommandBorrow<'_>, key: PaneKey) {
    // Step 1: reset the old base and offsets while detaching its parser registration.
    let ui = command.ui();
    let input = command
        .mux()
        .with_registry_and_pane_process_and_screens_mut(|_, processes, screens| {
            let pane = screens
                .get_mut(key)
                .expect("respawn pane screens are live");
            pane.base_mut()
                .reinit(
                    command
                        .server()
                        .with_input(None, |input| {
                            input
                                .emulator()
                                .settings()
                                .extended_keys
                        }),
                    Rc::clone(ui.hyperlinks()),
                    false,
                );
            let input = pane.take_input_parser();
            if let Some(record) = processes.get_mut(key) {
                record
                    .io_mut()
                    .reset_output_offsets();
            }
            input
        });

    // Step 2: unlink requests and stop sync only after releasing every store borrow.
    if let Some(input) = input {
        command
            .server()
            .with_input(Some(key), |borrow| input.release(borrow));
    }
}

/// Installs endpoint and parser ownership together after fork restores the signal mask.
/// Port of the `window_pane_set_event()` phase of `spawn_pane()`; notifications follow all releases.
///
/// # Panics
/// The spawned pane and both companions must remain registered.
fn install_spawn_event(command: CommandBorrow<'_>, key: PaneKey, descriptor: Option<OwnedFd>) {
    let previous = command
        .mux()
        .with_registry_and_pane_process_and_screens_mut(|models, processes, records| {
            let pane = models
                .pane_mut(key)
                .expect("spawn pane is live");
            let io = processes
                .get_mut(key)
                .expect("spawn pane process is live")
                .io_mut();
            let screens = records
                .get_mut(key)
                .expect("spawn pane screens are live");
            command
                .server()
                .with_input(None, |input| pane.set_event(input, io, screens, descriptor))
        });
    if let Some(previous) = previous {
        command
            .server()
            .with_input(Some(key), |input| previous.release(input));
    }
}

/// Projects base-grid dimensions into the kernel's 16-bit PTY size at the original spawn point.
/// Pixel products intentionally truncate just as `spawn_pane()` fills C's `struct winsize`.
///
/// # Panics
/// The pane's base screen must have been restored by its writer.
fn spawn_winsize(screens: &crate::emulator::PaneScreens, pixels: crate::kernel::geometry::Size) -> Winsize {
    let grid = screens
        .base()
        .grid();
    let columns = grid.width() as u16;
    let rows = grid.height() as u16;
    Winsize {
        ws_col: columns,
        ws_row: rows,
        // Cell-pixel products may exceed the winsize fields even for valid terminal dimensions.
        ws_xpixel: (pixels.width as u16).wrapping_mul(columns),
        ws_ypixel: (pixels.height as u16).wrapping_mul(rows),
    }
}

#[cfg(test)]
mod tests {
    use super::super::spawn_editor;
    use super::*;
    use crate::command::test_support::CommandFixture;
    use crate::emulator::test_support::pane_screens::settings;
    use crate::kernel::error::Message;
    use crate::mux::test_support::model_registry;
    use crate::process::EditorFile;
    use crate::server::test_support::editor_probe as probe;
    use crate::ui::mode::test_support::TestMode;
    use crate::ui::pane::editor_completion::EditorContinuation;
    use bstr::ByteSlice;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Installs paired file/completion ownership using the same short-store stages as production.
    fn install_editor(
        core: &CommandFixture,
        key: PaneKey,
        path: Option<BString>,
        pid: i32,
        callback: Rc<RefCell<Option<EditorContinuation>>>,
    ) {
        let replaced = core
            .mux_borrow()
            .with_pane_process_mut(key, |process| {
                let process = process.process_mut();
                process.install_editor(Box::new(EditorFile::new(path, pid)))
            })
            .unwrap();
        drop(replaced);
        let replaced = core
            .ui_borrow()
            .with_pane_ui_mut(key, |ui| ui.install_editor_completion(callback))
            .unwrap();
        drop(replaced);
    }

    /// Runs the same immediate server-to-command handoff as child-exit dispatch.
    fn finish_editor(core: &CommandFixture, pane: PaneKey) {
        if let Some(delivery) = crate::server::pane_editor::finish_editor(core.server_borrow(), pane) {
            crate::command::spawn::deliver_editor(core.command_borrow(), delivery);
        }
    }

    mod request_arguments {
        use super::*;
        use crate::language::{ArgString, ArgValue, Args, ArgumentParseSpec};

        /// Given raw positional words, when arguments are replaced, then bytes and empty words survive without stale words.
        #[test]
        fn replacing_arguments_keeps_raw_and_empty_words() {
            // Given
            let spec = ArgumentParseSpec {
                template: "",
                lower: 0,
                upper: u32::MAX,
                cb: None,
            };
            let mut values = [
                ArgValue::String(ArgString::from(b"spawn")),
                ArgValue::String(ArgString::from(b"\xff")),
                ArgValue::String(ArgString::default()),
            ];
            let arguments = spec
                .parse(&mut values, b"spawn", b"[argument ...]")
                .unwrap();
            let mut context = SpawnContext::default();
            context
                .argv
                .push(BString::from(b"stale"));
            // When
            context.set_arguments(
                arguments.count(),
                arguments
                    .values()
                    .iter()
                    .enumerate()
                    .filter_map(|(index, value)| {
                        if matches!(value, ArgValue::None) {
                            return None;
                        }
                        arguments
                            .string(index)
                            .map(AsRef::as_ref)
                    }),
            );
            // Then
            assert_eq!(context.argv, [BString::from(b"\xff"), BString::default()]);
            // When
            let arguments = Args::default();
            context.set_arguments(arguments.count(), std::iter::empty());
            // Then
            assert!(
                context
                    .argv
                    .is_empty(),
                "empty replacement kept stale arguments"
            );
        }
    }

    mod registry_spawn {
        use super::*;
        use crate::command::test_support::root::PaneFixture;
        use crate::control::ControlClients;
        use crate::events::Events;
        use crate::server::test_support::probe;

        /// Creation publishes initialized process/layout state before selecting the pane and reporting layout change.
        #[test]
        fn pane_created_precedes_selection_and_layout_notification() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mut context = context_for(&fixture);
            let session = context
                .session_key()
                .unwrap();
            let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
            let link = session_links::attach(core.server_borrow(), session, window, 1).unwrap();
            context.winlink = Some(link);
            context.pane = None;
            context.flags = SpawnFlags::EMPTY;
            let observed = Rc::new(RefCell::new(Vec::new()));
            let mut sinks = Vec::new();
            for (name, selected) in [(b"pane-created".as_slice(), false), (b"window-layout-changed", true)] {
                let observed = Rc::clone(&observed);
                sinks.push(
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        name,
                        probe::sink(move |event| {
                            let mux = event
                                .server()
                                .mux();
                            mux.with_registry_and_pane_process(|registry, processes| {
                                let window = registry
                                    .window(window)
                                    .unwrap();
                                let key = window
                                    .pane_keys()
                                    .next()
                                    .unwrap();
                                let pane = registry
                                    .pane(key)
                                    .unwrap();
                                assert!(
                                    pane.layout_cell()
                                        .is_some()
                                );
                                assert_eq!(window.active_key(), selected.then_some(key));
                                let process = processes
                                    .get(key)
                                    .unwrap()
                                    .process();
                                assert_eq!(process.pid(), 0);
                                assert!(
                                    process
                                        .tty()
                                        .is_empty()
                                );
                                assert!(
                                    process
                                        .shell()
                                        .is_some()
                                );
                                assert!(
                                    process
                                        .cwd()
                                        .is_some()
                                );
                            });
                            observed
                                .borrow_mut()
                                .push(
                                    event
                                        .name()
                                        .to_vec(),
                                );
                        }),
                    ),
                );
            }

            spawn_pane(core.command_borrow(), &mut context, None, None).unwrap();

            assert_eq!(*observed.borrow(), [b"pane-created".to_vec(), b"window-layout-changed".to_vec()]);
            for sink in sinks {
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
        }

        /// Active errors win without kill; kill still waits for endpoint closure before resetting either target.
        #[test]
        fn respawn_errors_precede_teardown_and_kill_requires_closed_endpoints() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let key = fixture.pane();
            let (descriptor, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
            install_spawn_event(core.command_borrow(), key, Some(descriptor.into()));
            let mux = core.mux_borrow();
            mux.with_pane_process_mut(key, |record| {
                let process = record.process_mut();
                process.set_shell(b"/bin/sh".into());
                process.set_cwd(b"/".into());
                record
                    .io_mut()
                    .output_offset_mut()
                    .set_used(17);
            })
            .unwrap();
            let mut context = context_for(&fixture);
            for (flags, suffix) in [
                (SpawnFlags::RESPAWN | SpawnFlags::EMPTY, b"still active".as_slice()),
                (SpawnFlags::RESPAWN | SpawnFlags::EMPTY | SpawnFlags::KILL, b"close pending".as_slice()),
            ] {
                context.flags = flags;
                let pane_error = spawn_pane(core.command_borrow(), &mut context, None, None).unwrap_err();
                let window_error = spawn_window(core.command_borrow(), &mut context, None, None).unwrap_err();
                assert!(
                    pane_error
                        .message()
                        .starts_with(b"pane ")
                );
                assert!(
                    window_error
                        .message()
                        .starts_with(b"window ")
                );
                assert!(
                    pane_error
                        .message()
                        .ends_with(suffix)
                );
                assert!(
                    window_error
                        .message()
                        .ends_with(suffix)
                );
                mux.with_pane_process(key, |record| {
                    assert_eq!(
                        record
                            .io()
                            .output_offset()
                            .used(),
                        17
                    );
                })
                .unwrap();
            }
            let endpoint = mux
                .with_pane_process_mut(key, |record| {
                    record
                        .io_mut()
                        .take_endpoint()
                })
                .unwrap();
            drop(endpoint);
            assert_eq!(spawn_pane(core.command_borrow(), &mut context, None, None).unwrap(), key);
        }

        /// Respawn retains its screen record and all current inherited/overridden settings across parser replacement.
        #[test]
        fn respawn_keeps_current_emulator_settings_and_screen_record() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let key = fixture.pane();
            let mux = core.mux_borrow();
            let window = mux.with_registry(|registry| {
                registry
                    .pane(key)
                    .unwrap()
                    .window_key()
                    .unwrap()
            });
            for (name, value) in [
                (b"allow-set-title".as_slice(), 0),
                (b"cursor-style", 6),
                (b"allow-passthrough", 2),
                (b"allow-rename", 1),
                (b"scroll-on-clear", 1),
                (b"alternate-screen", 0),
            ] {
                mux.with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(window)
                        .unwrap();
                    window
                        .options_mut()
                        .set_number(name, value);
                });
                crate::server::option_changes::OptionChanges::new(core.server_borrow()).push(name);
            }
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.options_mut()
                    .set_number(b"cursor-style", 3);
            });
            crate::server::option_changes::OptionChanges::new(core.server_borrow()).push(b"cursor-style");
            let expected = crate::mux::test_support::emulator_settings::resolve_pane_settings(
                core.options(OptionOwner::Pane(key)),
            );
            let address = mux
                .screens()
                .with_pane(key, std::ptr::from_ref)
                .unwrap();
            let mut context = context_for(&fixture);
            context.flags = SpawnFlags::RESPAWN | SpawnFlags::EMPTY;

            mux.with_pane_process_mut(key, |record| {
                let process = record.process_mut();
                process.set_shell(b"/bin/sh".into());
                process.set_cwd(b"/".into());
            })
            .unwrap();

            assert_eq!(spawn_pane(core.command_borrow(), &mut context, None, None).unwrap(), key);

            mux.screens()
                .with_pane(key, |screens| {
                    assert_eq!(std::ptr::from_ref(screens), address);
                    assert_eq!(settings(screens), expected);
                })
                .unwrap();
        }

        /// Replacing event ownership returns the previous lease for release outside the companion borrow.
        #[test]
        fn event_installation_releases_a_replaced_parser() {
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let screens = core
                .mux_borrow()
                .screens();
            let old = screens
                .with_pane(fixture.pane(), |screens| screens.input_parser_owner())
                .unwrap();
            let old = old.unwrap();
            assert_eq!(crate::command::test_support::root::registered_parser_count(core), 1);

            install_spawn_event(core.command_borrow(), fixture.pane(), None);

            assert_eq!(
                core.ui_borrow()
                    .emulator()
                    .with_input_parser(old, |_| ()),
                None
            );
            assert_eq!(crate::command::test_support::root::registered_parser_count(core), 1);
        }

        /// Given old pane state, when an empty respawn runs, then mode free precedes reset and PaneCreated.
        #[test]
        fn empty_respawn_resets_old_state_before_pane_created_without_changing_identity() {
            use crate::kernel::geometry::Point;
            use crate::mux::window::PaneFlags;
            use crate::ui::mode::descriptor::probe::ModeFixture;
            use crate::ui::mode::panes::WindowPanesFlags;

            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let key = fixture.pane();
            let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
            let mut context = context_for(&fixture);
            context.flags = SpawnFlags::RESPAWN | SpawnFlags::EMPTY;
            let mux = core.mux_borrow();
            let (id, old_parser) = mux.with_registry_and_pane_process_mut(|registry, processes| {
                let mut screens = mux
                    .screens()
                    .borrow_mut();
                let screen = screens
                    .get_mut(key)
                    .unwrap();
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                let process = processes
                    .get_mut(key)
                    .unwrap()
                    .process_mut();
                process.set_shell(BString::from(b"/bin/sh"));
                process.set_cwd(BString::from(b"/"));
                process.set_pid(12345);
                process.set_tty(BString::from(b"/dev/pts/old"));
                screen
                    .base_mut()
                    .set_cursor_x(7);
                processes
                    .get_mut(key)
                    .unwrap()
                    .io_mut()
                    .output_offset_mut()
                    .set_used(17);
                processes
                    .get_mut(key)
                    .unwrap()
                    .io_mut()
                    .set_base_offset(23);
                pane.insert_flags(PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN);
                (
                    pane.id(),
                    screen
                        .input_parser_owner()
                        .unwrap(),
                )
            });
            let client = crate::command::test_support::root::control::queued_client(core);
            core.client_borrow()
                .with_clients_mut(|clients| {
                    clients
                        .client_mut(client)
                        .unwrap()
                        .apply_flags(ClientFlags::CONTROL, ClientFlags::empty());
                });
            let control = ControlClients::new(core.control_borrow());
            control
                .context(client)
                .set_pane_off(key);
            control
                .context(client)
                .set_pane_on(key);
            assert_eq!(
                control
                    .context(client)
                    .pane_offset(id)
                    .offset
                    .unwrap()
                    .used(),
                17
            );
            assert_eq!(
                core.ui_borrow()
                    .emulator()
                    .with_input_parser(old_parser, |_| ()),
                Some(())
            );
            assert_eq!(crate::command::test_support::root::registered_parser_count(core), 1);

            // The VIEW witness keeps its test environment explicitly; ModeCtx does not expose a root.
            struct RespawnWitnessMode {
                inner: TestMode,
                core: std::rc::Weak<CommandFixture>,
            }
            impl crate::ui::test_support::mode_state::ModeStateScreen for RespawnWitnessMode {
                fn read_screen<R>(&self, read: impl FnOnce(&crate::emulator::screen::Screen) -> R) -> R {
                    self.inner
                        .read_screen(read)
                }

                fn with_screen_slot<R>(
                    &mut self,
                    access: impl FnOnce(&mut Option<Box<crate::emulator::screen::Screen>>) -> R,
                ) -> R {
                    self.inner
                        .with_screen_slot(access)
                }
            }

            // The existing editor slot carries a captured witness invoked synchronously by mode free.
            static MODE: ModeFixture =
                ModeFixture::new(&MODE, "respawn-witness", WindowPanesFlags::empty(), |mode, ()| {
                    // STATUSREADY is only set by record_exit_status, followed by app finish in production.
                    let state = mode.state::<RespawnWitnessMode>();
                    let root = state
                        .borrow()
                        .core
                        .clone();
                    let core = root
                        .upgrade()
                        .unwrap();
                    crate::server::test_support::pane_editor::abandon_editor(
                        core.server_borrow(),
                        mode.pane_key(),
                    )
                });
            assert!(crate::server::pane_mode::enter(
                core.server_borrow(),
                key,
                None,
                MODE.descriptor(),
                |mode, _| {
                    let mut screen = crate::emulator::screen::Screen::default();
                    screen.init(
                        mode.ui()
                            .screen_resources(),
                        20,
                        5,
                        0,
                    );
                    drop(mode.install_state(
                        RespawnWitnessMode {
                            inner: TestMode::new(Some(Box::new(screen))),
                            core: std::rc::Rc::downgrade(&core.shared_state()),
                        },
                        false,
                    ));
                    true
                },
                crate::ui::mode::descriptor::ModeInitArgs {
                    item: None,
                    target: None,
                    arguments: None
                },
                false,
            ));
            let free_log = Rc::clone(&log);
            // STATUSREADY with a zero raw status makes `finish` read the editor file, so the witness owns a real one.
            let root = soma_test_harness::repo_root().join("_ref/tmp");
            std::fs::create_dir_all(&root).unwrap();
            let editor_path = root.join(format!("editor-respawn-witness-{}.txt", std::process::id()));
            std::fs::write(&editor_path, b"").unwrap();
            install_editor(
                core,
                key,
                Some(BString::from(
                    editor_path
                        .as_os_str()
                        .as_encoded_bytes(),
                )),
                42,
                Rc::new(RefCell::new(Some(crate::server::test_support::editor_probe::completion(
                    move |server, _| {
                        let mux = server.mux();
                        mux.with_registry_and_pane_process(|registry, processes| {
                            let screens = mux
                                .screens()
                                .borrow();
                            let screen = screens
                                .get(key)
                                .unwrap();
                            let pane = registry
                                .pane(key)
                                .unwrap();
                            assert_eq!(
                                server
                                    .ui()
                                    .with_pane_ui(key, |ui| ui.current_mode_id())
                                    .unwrap(),
                                None
                            );
                            assert_eq!(
                                screen
                                    .base()
                                    .cursor_x(),
                                7
                            );
                            assert_eq!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                                    .output_offset()
                                    .used(),
                                17
                            );
                            assert_eq!(
                                processes
                                    .get(key)
                                    .unwrap()
                                    .io()
                                    .base_offset(),
                                23
                            );
                            assert_eq!(screen.input_parser_owner(), Some(old_parser));
                            assert!(
                                pane.flags()
                                    .contains(PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN)
                            );
                        });
                        assert_eq!(
                            server
                                .ui()
                                .emulator()
                                .with_input_parser(old_parser, |_| ()),
                            Some(())
                        );
                        assert_eq!(
                            crate::control::ControlClients::new(server.control())
                                .context(client)
                                .pane_offset(id)
                                .offset
                                .unwrap()
                                .used(),
                            17
                        );
                        free_log
                            .borrow_mut()
                            .push("mode free(old state intact)");
                    },
                )))),
            );
            let created_log = Rc::clone(&log);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"pane-created",
                probe::sink(move |event| {
                    let server = event.server();
                    let mux = server.mux();
                    mux.with_registry_and_pane_process(|registry, processes| {
                        let screens = mux
                            .screens()
                            .borrow();
                        let screen = screens
                            .get(key)
                            .unwrap();
                        let pane = registry
                            .pane(key)
                            .unwrap();
                        assert_eq!(pane.key(), Some(key));
                        assert_eq!(pane.id(), id);
                        assert_eq!(
                            server
                                .ui()
                                .with_pane_ui(key, |ui| ui.current_mode_id())
                                .unwrap(),
                            None
                        );
                        assert_eq!(
                            screen
                                .base()
                                .cursor(),
                            Point::default()
                        );
                        assert_ne!(screen.input_parser_owner(), Some(old_parser));
                        assert!(
                            screen
                                .input_parser_owner()
                                .is_some()
                        );
                        assert_eq!(
                            processes
                                .get(key)
                                .unwrap()
                                .io()
                                .output_offset()
                                .used(),
                            0
                        );
                        assert_eq!(
                            processes
                                .get(key)
                                .unwrap()
                                .io()
                                .pipe_offset()
                                .used(),
                            0
                        );
                        assert_eq!(
                            processes
                                .get(key)
                                .unwrap()
                                .io()
                                .base_offset(),
                            0
                        );
                        assert!(
                            !pane
                                .flags()
                                .intersects(PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN)
                        );
                    });
                    assert_eq!(
                        server
                            .ui()
                            .emulator()
                            .with_input_parser(old_parser, |_| ()),
                        None
                    );
                    assert_eq!(
                        crate::emulator::test_support::input::parser_count(
                            server
                                .ui()
                                .emulator()
                        ),
                        1
                    );
                    assert_eq!(
                        crate::control::ControlClients::new(server.control())
                            .context(client)
                            .pane_offset(id)
                            .offset
                            .unwrap()
                            .used(),
                        0
                    );
                    // These are observations at one boundary, not independent teardown callbacks.
                    created_log
                        .borrow_mut()
                        .extend([
                            "PaneCreated(base reinitialized, old parser unregistered, offsets reset)",
                            "PaneCreated(control reset, status cleared, identity retained)",
                        ]);
                }),
            );

            // When
            assert_eq!(spawn_pane(core.command_borrow(), &mut context, None, None).unwrap(), key);
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);

            // Then
            mux.with_pane_process(key, |record| {
                assert_eq!(
                    record
                        .process()
                        .pid(),
                    0
                );
                assert!(
                    record
                        .process()
                        .tty()
                        .is_empty()
                );
            })
            .unwrap();
            assert_eq!(
                *log.borrow(),
                [
                    "mode free(old state intact)",
                    "PaneCreated(base reinitialized, old parser unregistered, offsets reset)",
                    "PaneCreated(control reset, status cleared, identity retained)",
                ]
            );
        }

        /// Given a multi-pane window, when empty respawn runs, then layout clear precedes other-pane free and first-pane restore.
        #[test]
        fn empty_window_respawn_retains_first_pane_after_layout_clear_and_other_pane_cleanup() {
            use crate::kernel::geometry::Size;
            use crate::mux::window::PaneFlags;
            use crate::ui::prompt::options::PromptOptions;
            use crate::ui::prompt::{
                Prompt, PromptContinuation, PromptFlags, PromptKind, PromptResult,
                continuation::probe::PromptProbe,
            };
            use crate::ui::test_support as U;

            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let first = fixture.pane();
            let mut context = context_for(&fixture);
            context.flags = SpawnFlags::RESPAWN | SpawnFlags::EMPTY | SpawnFlags::DETACHED;
            let (window, id) = core
                .mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(first)
                        .unwrap();
                    let process = processes
                        .get_mut(first)
                        .unwrap()
                        .process_mut();
                    process.set_shell(BString::from(b"/bin/sh"));
                    process.set_cwd(BString::from(b"/"));
                    (
                        pane.window_key()
                            .unwrap(),
                        pane.id(),
                    )
                });
            let second = add_pane(core.server_borrow(), window, Some(first), 0, SpawnFlags::empty());
            let third = add_pane(core.server_borrow(), window, Some(second), 0, SpawnFlags::empty());
            let size = Size {
                width: 40,
                height: 10,
            };
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(window)
                        .unwrap();
                    crate::mux::test_support::window::set_size(window, size);
                    crate::mux::test_support::window::set_active_key(window, Some(third));
                    assert!(
                        window
                            .layout_root()
                            .is_some()
                    );
                });
            let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
            for (key, label) in [
                (second, "second on_free(layout cleared, first retained)"),
                (third, "third on_free(layout cleared, first retained)"),
            ] {
                let callback_log = Rc::clone(&log);
                let root = std::rc::Rc::downgrade(&core.shared_state());
                let prompt = Prompt::new(
                    core.ui_borrow()
                        .prompt(),
                    PromptOptions {
                        flags: PromptFlags::NO_FORMAT,
                        continuation: Some(PromptContinuation::Probe(PromptProbe::new(
                            crate::command::test_support::prompt_probe::observer(|_, _, _, _| {
                                PromptResult::PROMPT_CONTINUE
                            }),
                            Some(Box::new(move || {
                                let core = root
                                    .upgrade()
                                    .unwrap();
                                core.mux_borrow()
                                    .with_registry(|registry| {
                                        let window = registry
                                            .window(window)
                                            .unwrap();
                                        assert_eq!(window.layout_root(), None);
                                        assert!(
                                            !window
                                                .panes()
                                                .contains(&first)
                                        );
                                        assert!(
                                            !window
                                                .panes()
                                                .contains(&key)
                                        );
                                        let retained = registry
                                            .pane(first)
                                            .unwrap();
                                        assert_eq!(retained.id(), id);
                                        assert!(
                                            !retained
                                                .flags()
                                                .contains(PaneFlags::DESTROYED)
                                        );
                                        assert_eq!(retained.layout_cell(), None);
                                        assert!(
                                            registry
                                                .pane(key)
                                                .unwrap()
                                                .flags()
                                                .contains(PaneFlags::DESTROYED)
                                        );
                                    });
                                callback_log
                                    .borrow_mut()
                                    .push(label);
                            })),
                        ))),
                        ..PromptOptions::default()
                    },
                );
                let replaced = core
                    .ui_borrow()
                    .with_pane_ui_mut(key, |ui| {
                        U::pane_ui::install_prompt(
                            ui,
                            prompt,
                            Rc::new(U::pane_prompt::new(None, PromptKind::default())),
                        )
                    })
                    .unwrap();
                assert!(replaced.is_none());
            }
            let created_log = Rc::clone(&log);
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"pane-created",
                probe::sink(move |event| {
                    event
                        .server()
                        .mux()
                        .with_registry(|registry| {
                            let window = registry
                                .window(window)
                                .unwrap();
                            assert_eq!(window.panes(), [first]);
                            assert_eq!(window.active_key(), Some(first));
                            assert!(
                                window
                                    .layout_root()
                                    .is_some()
                            );
                            let pane = registry
                                .pane(first)
                                .unwrap();
                            assert_eq!(pane.key(), Some(first));
                            assert_eq!(pane.id(), id);
                            assert_eq!(pane.size(), size);
                            assert!(
                                pane.layout_cell()
                                    .is_some()
                            );
                            for key in [second, third] {
                                assert!(
                                    registry
                                        .pane(key)
                                        .unwrap()
                                        .flags()
                                        .contains(PaneFlags::DESTROYED)
                                );
                            }
                        });
                    created_log
                        .borrow_mut()
                        .push("PaneCreated(first restored/resized, layout rebuilt, active set)");
                }),
            );

            // When
            let link = context
                .winlink_key()
                .unwrap();
            assert_eq!(spawn_window(core.command_borrow(), &mut context, None, None).unwrap(), link);
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .remove_sink(sink);

            // Then
            assert_eq!(context.pane_key(), Some(first));
            assert_eq!(
                *log.borrow(),
                [
                    "second on_free(layout cleared, first retained)",
                    "third on_free(layout cleared, first retained)",
                    "PaneCreated(first restored/resized, layout rebuilt, active set)",
                ]
            );
        }

        /// Given a preblocked signal, when an empty pane is spawned, then the exact mask is restored.
        #[test]
        fn empty_pane_spawn_restores_the_callers_signal_mask() {
            use nix::sys::signal::{SigSet, SigmaskHow, Signal, sigprocmask};
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            core.mux_borrow()
                .with_pane_process_mut(fixture.pane(), |pane| {
                    let pane = pane.process_mut();
                    pane.set_argv(Vec::new());
                    pane.set_shell(BString::from(b"/bin/sh"));
                    pane.set_cwd(BString::from(b"/"));
                })
                .unwrap();
            let mut blocked = SigSet::empty();
            blocked.add(Signal::SIGUSR1);
            let mut original = SigSet::empty();
            sigprocmask(SigmaskHow::SIG_BLOCK, Some(&blocked), Some(&mut original)).unwrap();
            let expected = SigSet::thread_get_mask().unwrap();
            let mut context = context_for(&fixture);
            context.flags = SpawnFlags::RESPAWN | SpawnFlags::KILL | SpawnFlags::EMPTY;
            // When
            let result = spawn_pane(core.command_borrow(), &mut context, None, None);
            let actual = SigSet::thread_get_mask().unwrap();
            sigprocmask(SigmaskHow::SIG_SETMASK, Some(&original), None).unwrap();
            // Then
            assert_eq!(result.unwrap(), fixture.pane(), "respawn changed pane identity");
            assert_eq!(actual, expected, "spawn changed the caller's signal mask");
        }

        /// Uses the registered session, link and pane already supplied by the input fixture.
        fn context_for(fixture: &PaneFixture) -> SpawnContext {
            fixture
                .core()
                .mux_borrow()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    let window = registry
                        .window(
                            pane.window_key()
                                .unwrap(),
                        )
                        .unwrap();
                    let winlink = *window
                        .winlinks()
                        .first()
                        .unwrap();
                    SpawnContext {
                        session: registry
                            .winlink(winlink)
                            .unwrap()
                            .session_key(),
                        winlink: Some(winlink),
                        pane: Some(fixture.pane()),
                        ..Default::default()
                    }
                })
        }

        #[test]
        fn window_default_command_overrides_session_default_for_new_panes_only() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let session = context_for(&fixture)
                .session_key()
                .unwrap();
            let mux = core.mux_borrow();
            mux.with_registry_mut(|registry| {
                registry
                    .session_mut(session)
                    .unwrap()
                    .options_mut()
                    .set_string(b"default-command", b"session-command", false);
            });
            for (index, (window_command, explicit, expected)) in [
                (b"window-command".as_slice(), None, b"window-command".as_slice()),
                (b"", None, b"session-command"),
                (b"window-command", Some(b"explicit-command".as_slice()), b"explicit-command"),
            ]
            .into_iter()
            .enumerate()
            {
                let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
                let link =
                    session_links::attach(core.server_borrow(), session, window, index as i32 + 1).unwrap();
                mux.with_registry_mut(|registry| {
                    registry
                        .window_mut(window)
                        .unwrap()
                        .options_mut()
                        .set_string(b"window-default-command", window_command, false);
                });
                let mut context = SpawnContext {
                    session: Some(session),
                    winlink: Some(link),
                    flags: SpawnFlags::EMPTY | SpawnFlags::DETACHED,
                    ..Default::default()
                };
                if let Some(command) = explicit {
                    context
                        .argv
                        .push(BString::from(command));
                }
                let pane = spawn_pane(core.command_borrow(), &mut context, None, None).unwrap();
                mux.with_pane_process(pane, |record| {
                    assert_eq!(
                        record
                            .process()
                            .argv(),
                        [BString::from(expected)]
                    )
                })
                .unwrap();
                let mut respawn = SpawnContext {
                    session: Some(session),
                    winlink: Some(link),
                    pane: Some(pane),
                    flags: SpawnFlags::EMPTY | SpawnFlags::RESPAWN,
                    ..Default::default()
                };
                spawn_pane(core.command_borrow(), &mut respawn, None, None).unwrap();
                mux.with_pane_process(pane, |record| {
                    assert_eq!(
                        record
                            .process()
                            .argv(),
                        [BString::from(expected)]
                    )
                })
                .unwrap();
            }
        }

        /// Given an empty detached window request, when creating and respawning it, then inputs,
        /// selection and identities survive, and notifications allow registry re-entry in C order.
        #[test]
        fn empty_window_creation_and_respawn_preserve_inputs_identity_and_event_order() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mut context = context_for(&fixture);
            let original_link = context.winlink;
            context.winlink = None;
            context.pane = None;
            context.name = Some(BString::from(b"window-\xff"));
            context.argv = vec![BString::from(b"command-\xfe\0stored")];
            context.cwd = Some(BString::from(b"/cwd-\xff\0ignored"));
            context.set_index(Some(1));
            context.flags = SpawnFlags::EMPTY | SpawnFlags::DETACHED;
            let observed = Rc::new(RefCell::new(Vec::new()));
            let mut sinks = Vec::new();
            for name in [b"pane-created".as_slice(), b"window-created", b"window-linked"] {
                let observed = Rc::clone(&observed);
                sinks.push(
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(
                        name,
                        probe::sink(move |event| {
                            event
                                .server()
                                .mux()
                                .with_registry(|registry| {
                                    assert!(
                                        model_registry::window_keys(registry)
                                            .next()
                                            .is_some(),
                                        "event lost its model root"
                                    );
                                });
                            observed
                                .borrow_mut()
                                .push(
                                    event
                                        .name()
                                        .to_vec(),
                                );
                        }),
                    ),
                );
            }

            // When
            let link = spawn_window(core.command_borrow(), &mut context, None, None).unwrap();
            let mux = core.mux_borrow();
            let (window_key, pane_key) = mux.with_registry_and_pane_process(|registry, processes| {
                let winlink = registry
                    .winlink(link)
                    .unwrap();
                let window_key = winlink
                    .window_key()
                    .unwrap();
                let window = registry
                    .window(window_key)
                    .unwrap();
                let pane_key = window
                    .active_key()
                    .unwrap();
                let pane = registry
                    .pane(pane_key)
                    .unwrap();
                assert_eq!(window.name(), b"window-\xff", "explicit window name changed");
                let process = processes
                    .get(pane_key)
                    .unwrap()
                    .process();
                assert_eq!(process.argv(), [BString::from(b"command-\xfe\0stored")], "stored argv changed");
                assert_eq!(
                    process
                        .cwd()
                        .unwrap(),
                    b"/cwd-\xff",
                    "cwd crossed its NUL boundary"
                );
                assert!(
                    processes
                        .get(pane_key)
                        .unwrap()
                        .io()
                        .descriptor()
                        .is_none(),
                    "empty pane acquired a PTY"
                );
                assert!(
                    pane.flags()
                        .contains(crate::mux::window::PaneFlags::EMPTY),
                    "empty flag lost"
                );
                assert!(
                    !mux.screens()
                        .with_pane(pane_key, |screen| screen
                            .base()
                            .mode()
                            .contains(ScreenMode::CURSOR))
                        .unwrap(),
                    "empty pane kept its cursor"
                );
                assert!(
                    mux.screens()
                        .with_pane(pane_key, |screen| screen
                            .base()
                            .mode()
                            .contains(ScreenMode::CRLF))
                        .unwrap(),
                    "empty pane lost CRLF mode"
                );
                assert_eq!(
                    registry
                        .session(
                            context
                                .session
                                .unwrap()
                        )
                        .unwrap()
                        .current_key(),
                    original_link
                );
                (window_key, pane_key)
            });
            assert_eq!(
                *observed.borrow(),
                [b"pane-created".to_vec(), b"window-created".to_vec(), b"window-linked".to_vec()],
                "creation notification order changed"
            );
            for sink in sinks {
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .remove_sink(sink);
            }
            mux.with_registry_and_pane_process_mut(|registry, processes| {
                let pane = registry
                    .pane_mut(pane_key)
                    .unwrap();
                processes
                    .get_mut(pane_key)
                    .unwrap()
                    .io_mut()
                    .output_offset_mut()
                    .set_used(17);
                processes
                    .get_mut(pane_key)
                    .unwrap()
                    .io_mut()
                    .set_base_offset(23);
                pane.insert_flags(
                    crate::mux::window::PaneFlags::STATUSREADY | crate::mux::window::PaneFlags::STATUSDRAWN,
                );
            });
            context.flags = SpawnFlags::EMPTY | SpawnFlags::RESPAWN | SpawnFlags::DETACHED;
            assert_eq!(
                spawn_window(core.command_borrow(), &mut context, None, None).unwrap(),
                link,
                "respawn replaced its link"
            );

            // Then
            mux.with_registry_and_pane_process(|registry, processes| {
                let window = registry
                    .window(window_key)
                    .unwrap();
                let pane = registry
                    .pane(pane_key)
                    .unwrap();
                assert_eq!(window.active_key(), Some(pane_key), "respawn replaced its retained pane");
                assert_eq!(
                    processes
                        .get(pane_key)
                        .unwrap()
                        .io()
                        .output_offset()
                        .used(),
                    0,
                    "respawn retained its output offset"
                );
                assert_eq!(
                    processes
                        .get(pane_key)
                        .unwrap()
                        .io()
                        .base_offset(),
                    0,
                    "respawn retained its base offset"
                );
                assert_eq!(
                    processes
                        .get(pane_key)
                        .unwrap()
                        .io()
                        .pipe_offset()
                        .used(),
                    0,
                    "respawn retained its pipe offset"
                );
                assert!(
                    !pane
                        .flags()
                        .intersects(
                            crate::mux::window::PaneFlags::STATUSREADY
                                | crate::mux::window::PaneFlags::STATUSDRAWN,
                        ),
                    "respawn retained its exit status flags"
                );
                assert_eq!(window.panes(), [pane_key], "respawn pane order changed");
                assert!(
                    pane.layout_cell()
                        .is_some(),
                    "respawn failed to restore the pane layout"
                );
                assert!(
                    mux.screens()
                        .with_pane(pane_key, |screen| screen
                            .input_parser_owner()
                            .is_some())
                        .unwrap(),
                    "respawn failed to install its parser"
                );
                assert_eq!(
                    processes
                        .get(pane_key)
                        .unwrap()
                        .process()
                        .argv(),
                    [BString::from(b"command-\xfe\0stored")],
                    "respawn replaced stored argv"
                );
                assert_eq!(
                    processes
                        .get(pane_key)
                        .unwrap()
                        .process()
                        .cwd()
                        .unwrap(),
                    b"/cwd-\xff",
                    "respawn replaced stored cwd"
                );
            });
        }

        /// Given an occupied index, when creating without kill, then the original error and link remain.
        #[test]
        fn occupied_index_keeps_window() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let mut context = context_for(&fixture);
            context.set_index(Some(0));

            // When / Then
            assert_eq!(
                spawn_window(
                    fixture
                        .core()
                        .command_borrow(),
                    &mut context,
                    None,
                    None
                )
                .unwrap_err()
                .message(),
                b"index 0 in use"
            );
            fixture
                .core()
                .mux_borrow()
                .with_registry(|registry| {
                    assert_eq!(
                        registry
                            .session(
                                context
                                    .session
                                    .unwrap()
                            )
                            .unwrap()
                            .current_key(),
                        context.winlink
                    );
                    assert_eq!(
                        model_registry::window_keys(registry).count(),
                        1,
                        "failed spawn created a window"
                    );
                });
        }

        /// Given occupied indices, when no index is requested, then the first free index at the base is used.
        #[test]
        fn next_free_index_respects_the_base_and_skips_occupied_slots() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            for (base, occupied, expected) in [(0, [0, 2], 1), (5, [5, 7], 6)] {
                let fixture = PaneFixture::new(0);
                let core = fixture.core();
                let mut context = context_for(&fixture);
                let session = context
                    .session_key()
                    .unwrap();
                core.mux_borrow()
                    .with_registry_mut(|registry| {
                        registry
                            .session_mut(session)
                            .unwrap()
                            .options_mut()
                            .set_number(b"base-index", base);
                    });
                context.set_flags(SpawnFlags::EMPTY | SpawnFlags::DETACHED);
                for index in occupied {
                    if index == 0 {
                        continue;
                    }
                    context.set_index(Some(index));
                    spawn_window(core.command_borrow(), &mut context, None, None).unwrap();
                }

                // When
                context.set_index(None);
                let link = spawn_window(core.command_borrow(), &mut context, None, None).unwrap();

                // Then
                core.mux_borrow()
                    .with_registry(|registry| {
                        assert_eq!(
                            registry
                                .winlink(link)
                                .unwrap()
                                .index(),
                            expected,
                            "base {base}"
                        );
                        for index in occupied {
                            assert!(
                                registry
                                    .session(session)
                                    .unwrap()
                                    .winlink_at_index(index)
                                    .is_some()
                            );
                        }
                    });
            }
        }

        /// Given the current index, when kill replaces it with a detached request, then the replacement is selected.
        #[test]
        fn kill_replacement_preserves_the_index_and_selects_the_new_current_window() {
            // Given
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let mut context = context_for(&fixture);
            let old_link = context
                .winlink_key()
                .unwrap();
            let session = context
                .session_key()
                .unwrap();
            context.set_index(Some(0));
            context.set_flags(SpawnFlags::KILL | SpawnFlags::EMPTY | SpawnFlags::DETACHED);

            // When
            let link = spawn_window(core.command_borrow(), &mut context, None, None).unwrap();

            // Then
            assert_ne!(link, old_link, "kill retained the old link");
            core.mux_borrow()
                .with_registry(|registry| {
                    assert_eq!(
                        registry
                            .session(session)
                            .unwrap()
                            .winlink_at_index(0),
                        Some(link),
                        "kill kept the old indexed link"
                    );
                    assert_eq!(
                        registry
                            .winlink(link)
                            .unwrap()
                            .index(),
                        0
                    );
                    assert_eq!(
                        registry
                            .session(session)
                            .unwrap()
                            .current_key(),
                        Some(link)
                    );
                    assert_eq!(model_registry::window_keys(registry).count(), 1, "kill retained the old window");
                });
        }

        /// Given an invalid modal request or an existing modal pane, when spawning, then both guards
        /// return the original result before creating a pane or invoking an editor callback.
        #[test]
        fn modal_guards_prevent_effects() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mut context = context_for(&fixture);
            context.flags = SpawnFlags::MODAL;

            // When / Then
            assert_eq!(
                spawn_pane(core.command_borrow(), &mut context, None, None)
                    .unwrap_err()
                    .message(),
                b"modal pane must be floating"
            );
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    let window = pane
                        .window_key()
                        .unwrap();
                    registry
                        .window_mut(window)
                        .unwrap()
                        .begin_modal(fixture.pane());
                });
            context
                .flags
                .insert(SpawnFlags::FLOATING);
            assert_eq!(
                spawn_pane(core.command_borrow(), &mut context, None, None)
                    .unwrap_err()
                    .message(),
                b"window already has a modal pane"
            );
            let client = core
                .client_borrow()
                .with_clients(|clients| clients.client_keys()[0]);
            assert!(
                spawn_editor(core.command_borrow(), client, b"raw-\xff", EditorContinuation::Discard).is_none()
            );
            core.mux_borrow()
                .with_registry(|registry| {
                    let pane = registry
                        .pane(fixture.pane())
                        .unwrap();
                    let window = pane
                        .window_key()
                        .unwrap();
                    assert_eq!(
                        registry
                            .window(window)
                            .unwrap()
                            .panes(),
                        [fixture.pane()],
                        "modal guard created a pane"
                    );
                });
        }
    }

    mod command_inputs {
        use super::*;

        /// Given explicit argv with a NUL suffix, when preparing exec, then stored bytes stay owned
        /// while only the C-visible prefix reaches the child.
        #[test]
        fn stored_arguments_and_exec_arguments_have_distinct_nul_boundaries() {
            // Given
            let mut context = SpawnContext {
                argv: vec![BString::from(b"program-\xff"), BString::from(b"value\0suffix")],
                ..Default::default()
            };
            let mut pane = PaneProcess::default();

            // When
            context.apply_command(&mut pane, None, Some(BString::from(b"/cwd-\xfe")));
            let command = SpawnCommand::new(
                b"/bin/sh",
                pane.cwd()
                    .unwrap(),
                pane.argv(),
            );

            // Then
            assert_eq!(pane.argv()[1], b"value\0suffix", "stored argv lost bytes");
            assert_eq!(command.argv[0].as_slice(), b"program-\xff", "exec program changed");
            assert_eq!(command.argv[1].as_slice(), b"value", "exec argument crossed its NUL boundary");
            assert_eq!(
                command
                    .cwd
                    .as_slice(),
                b"/cwd-\xfe",
                "exec cwd changed"
            );
        }

        /// Given a raw session name, when reporting a busy target, then its bytes and suffix are exact.
        #[test]
        fn busy_targets_keep_raw_names() {
            // Given / When / Then
            assert_eq!(
                MuxError::WindowActive {
                    session: BString::from(b"session-\xff"),
                    index: 3
                }
                .message(),
                b"window session-\xff:3 still active"
            );
            assert_eq!(
                MuxError::PaneClosePending {
                    session: BString::from(b"session-\xfe"),
                    window_index: 3,
                    pane_index: 0
                }
                .message(),
                b"pane session-\xfe:3.0 close pending"
            );
        }

        /// Given raw argv and cwd, when applying a spawn request, then ownership transfers and cwd
        /// stops at the C string boundary without changing non-UTF-8 bytes.
        #[test]
        fn explicit_arguments_transfer_and_cwd_preserves_bytes() {
            // Given
            let mut context = SpawnContext {
                argv: vec![BString::from(b"printf"), BString::from(b"raw-\xff")],
                ..Default::default()
            };
            let mut pane = PaneProcess::default();
            // When
            context.apply_command(&mut pane, None, Some(BString::from(b"/cwd-\xfe\0ignored")));
            // Then
            assert_eq!(pane.argv(), [BString::from(b"printf"), BString::from(b"raw-\xff")]);
            assert!(
                context
                    .argv
                    .is_empty(),
                "argv ownership was not transferred"
            );
            assert_eq!(pane.cwd(), Some(b"/cwd-\xfe".as_bstr()));
        }

        /// Given stored respawn inputs, when no replacement is supplied, then argv and cwd remain intact.
        #[test]
        fn respawn_without_replacements_keeps_existing_inputs() {
            // Given
            let mut context = SpawnContext::default();
            let mut pane = PaneProcess::default();
            pane.set_argv(vec![BString::from(b"old-\xff")]);
            pane.set_cwd(BString::from(b"/old"));
            // When
            context.apply_command(&mut pane, None, None);
            // Then
            assert_eq!(pane.argv(), [BString::from(b"old-\xff")]);
            assert_eq!(pane.cwd(), Some(b"/old".as_bstr()));
        }

        /// Given a default command with a NUL suffix, when applied, then only the C-visible prefix is stored.
        #[test]
        fn default_command_replaces_argv_at_the_nul_boundary() {
            // Given
            let mut context = SpawnContext::default();
            let mut pane = PaneProcess::default();
            pane.set_argv(vec![BString::from(b"old")]);
            // When / Then
            context.apply_command(&mut pane, Some(BString::from(b"new-\xff\0ignored")), None);
            assert_eq!(pane.argv(), [BString::from(b"new-\xff")]);
            context.apply_command(&mut pane, Some(BString::from(b"\0ignored")), None);
            assert!(
                pane.argv()
                    .is_empty(),
                "empty default command did not select a login shell"
            );
        }

        /// Given a relative raw cwd, when joined to its base, then bytes and the empty-cwd rule are preserved.
        #[test]
        fn relative_cwd_join_preserves_raw_bytes_and_empty_request() {
            // Given / When / Then
            assert_eq!(make_absolute_cwd(BString::from(b"child-\xff"), b"/base-\xfe"), b"/base-\xfe/child-\xff");
            assert_eq!(make_absolute_cwd(BString::default(), b"/base"), b"/base");
        }
    }

    mod editor_completion {
        use super::*;
        use crate::mux::test_support::pane;
        use crate::process::PaneProcessRecord;
        use crate::ui::pane::editor_completion::{SpawnEditorState, spawn_cancel_editor};
        use std::os::unix::ffi::OsStrExt;

        /// Registers model, process and presentation owners for editor fixtures.
        fn register_editor_pane(core: &CommandFixture, pane: Pane) -> PaneKey {
            let key = core
                .mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let key = model_registry::insert_pane(registry, pane);
                    processes
                        .register(key, PaneProcessRecord::default())
                        .unwrap();
                    key
                });
            core.ui_borrow()
                .panes()
                .register(key);
            key
        }

        /// Given a successful editor, when completion is delivered, then its file exists until delivery returns.
        #[test]
        fn successful_editor_delivers_before_unlink() {
            // Given
            let core = crate::command::test_support::test_core();
            let root = soma_test_harness::repo_root().join("_ref/tmp");
            std::fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("editor-delivery-success-{}.txt", std::process::id()));
            std::fs::write(&path, b"edited\0\xff").unwrap();
            let key = register_editor_pane(&core, pane::empty());
            let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
            let callback_log = Rc::clone(&log);
            let callback_path = path.clone();
            install_editor(
                &core,
                key,
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                42,
                Rc::new(RefCell::new(Some(probe::completion(move |server, bytes| {
                    assert_eq!(bytes, b"edited\0\xff");
                    assert!(callback_path.exists());
                    server
                        .mux()
                        .with_registry_and_pane_process_mut(|registry, processes| {
                            registry
                                .pane_mut(key)
                                .unwrap();
                            assert!(
                                !processes
                                    .get_mut(key)
                                    .unwrap()
                                    .process_mut()
                                    .editor_pending()
                            );
                        });
                    let ui = server.ui();
                    assert!(
                        ui.with_pane_ui_mut(key, |ui| ui.take_editor_completion())
                            .flatten()
                            .is_none()
                    );
                    callback_log
                        .borrow_mut()
                        .push("callback(file exists)");
                })))),
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    pane.record_exit_status(
                        processes
                            .get_mut(key)
                            .unwrap()
                            .process_mut(),
                        0,
                    );
                });

            // When
            finish_editor(&core, key);

            // Then
            assert!(!path.exists());
            log.borrow_mut()
                .push("unlinked");
            finish_editor(&core, key);
            assert_eq!(*log.borrow(), ["callback(file exists)", "unlinked"]);
        }

        /// Given a failed editor with a real file, when completion runs, then empty replacement precedes unlink.
        #[test]
        fn failed_editor_delivers_empty_before_unlink() {
            // Given
            let core = crate::command::test_support::test_core();
            let root = soma_test_harness::repo_root().join("_ref/tmp");
            std::fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("editor-delivery-failure-{}.txt", std::process::id()));
            std::fs::write(&path, b"must not be delivered").unwrap();
            let key = register_editor_pane(&core, pane::empty());
            let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
            let callback_log = Rc::clone(&log);
            let callback_path = path.clone();
            install_editor(
                &core,
                key,
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                42,
                Rc::new(RefCell::new(Some(probe::completion(move |server, bytes| {
                    assert!(bytes.is_empty());
                    assert!(callback_path.exists());
                    server
                        .mux()
                        .with_registry_and_pane_process_mut(|registry, processes| {
                            registry
                                .pane_mut(key)
                                .unwrap();
                            assert!(
                                !processes
                                    .get_mut(key)
                                    .unwrap()
                                    .process_mut()
                                    .editor_pending()
                            );
                        });
                    let ui = server.ui();
                    assert!(
                        ui.with_pane_ui_mut(key, |ui| ui.take_editor_completion())
                            .flatten()
                            .is_none()
                    );
                    callback_log
                        .borrow_mut()
                        .push("callback(file exists)");
                })))),
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    pane.record_exit_status(
                        processes
                            .get_mut(key)
                            .unwrap()
                            .process_mut(),
                        7 << 8,
                    );
                });

            // When
            finish_editor(&core, key);

            // Then
            assert!(!path.exists());
            log.borrow_mut()
                .push("unlinked");
            finish_editor(&core, key);
            assert_eq!(*log.borrow(), ["callback(file exists)", "unlinked"]);
        }

        /// Given a cancelled pane-owned editor, when its handle drops and the pane finishes, then only the owner unlinks.
        #[test]
        fn cancelled_editor_unlinks_only_when_the_pane_owned_state_drops() {
            // Given
            let core = crate::command::test_support::test_core();
            let root = soma_test_harness::repo_root().join("_ref/tmp");
            std::fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("editor-delivery-cancel-{}.txt", std::process::id()));
            std::fs::write(&path, b"cancelled").unwrap();
            let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
            let callback_log = Rc::clone(&log);
            let callback: Rc<RefCell<Option<EditorContinuation>>> =
                Rc::new(RefCell::new(Some(probe::completion(move |_, _| {
                    callback_log
                        .borrow_mut()
                        .push("unexpected delivery");
                }))));
            let handle = SpawnEditorState::new(42, Rc::clone(&callback));
            let key = register_editor_pane(&core, pane::empty());
            install_editor(
                &core,
                key,
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                42,
                callback,
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    registry
                        .pane_mut(key)
                        .unwrap()
                        .record_exit_status(
                            processes
                                .get_mut(key)
                                .unwrap()
                                .process_mut(),
                            0,
                        );
                });

            // When
            spawn_cancel_editor(Some(&handle));
            drop(handle);
            assert!(path.exists());
            log.borrow_mut()
                .push("handle dropped(file exists)");
            finish_editor(&core, key);

            // Then
            assert!(!path.exists());
            log.borrow_mut()
                .push("unlinked");
            finish_editor(&core, key);
            assert_eq!(*log.borrow(), ["handle dropped(file exists)", "unlinked"]);
        }

        /// Given a cancelled editor, when its pane completes twice, then the callback is never delivered.
        #[test]
        fn cancelled_editor_is_removed_without_delivery() {
            // Given
            let core = crate::command::test_support::test_core();
            let callback: Rc<RefCell<Option<EditorContinuation>>> =
                Rc::new(RefCell::new(Some(probe::completion(|_, _| panic!("cancelled editor delivered")))));
            spawn_cancel_editor(Some(&SpawnEditorState::new(42, Rc::clone(&callback))));
            let key = register_editor_pane(&core, pane::empty());
            install_editor(&core, key, None, 42, callback);

            // When
            finish_editor(&core, key);
            finish_editor(&core, key);

            // Then
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    registry
                        .pane_mut(key)
                        .unwrap();
                    assert!(
                        !processes
                            .get_mut(key)
                            .unwrap()
                            .process_mut()
                            .editor_pending()
                    )
                });
        }

        /// Given an editor-owned raw file, when a cancellation handle is dropped, then only the
        /// owning state removes the path and binary contents remain readable until that point.
        #[test]
        fn cancellation_handle_does_not_unlink_the_editors_file() {
            // Given
            let root = soma_test_harness::repo_root().join("_ref/tmp");
            std::fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("mux-editor-owner-{}.txt", std::process::id()));
            std::fs::write(&path, b"raw\0\xff\n").unwrap();
            let file = EditorFile::new(
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                42,
            );
            let callback = Rc::new(RefCell::new(None));
            let editor = SpawnEditorState::new(42, Rc::clone(&callback));

            // When
            drop(SpawnEditorState::new(42, callback));

            // Then
            assert_eq!(
                file.read_buffer()
                    .unwrap(),
                b"raw\0\xff\n",
                "editor contents changed"
            );
            assert!(path.exists(), "cancellation handle unlinked the owned path");
            drop(editor);
            drop(file);
            assert!(!path.exists(), "editor owner did not unlink its path");
        }

        /// Given a successful editor with raw file bytes, when it finishes, then completion runs once,
        /// after the pane releases editor ownership and every registry borrow has ended.
        #[test]
        fn completion_transfers_bytes_once_and_allows_registry_reentry() {
            // Given
            let core = crate::command::test_support::test_core();
            let root = soma_test_harness::repo_root().join("_ref/tmp");
            std::fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("mux-editor-{}.txt", std::process::id()));
            let expected = b"edited\0raw-\xff\n";
            std::fs::write(&path, expected).unwrap();
            let key = register_editor_pane(&core, pane::empty());
            let received = Rc::new(RefCell::new(Vec::new()));
            let output = Rc::clone(&received);
            let callback: Rc<RefCell<Option<EditorContinuation>>> =
                Rc::new(RefCell::new(Some(probe::completion(move |server, bytes| {
                    assert!(
                        server
                            .mux()
                            .with_registry_and_pane_process_mut(|registry, processes| {
                                registry
                                    .pane_mut(key)
                                    .unwrap();
                                !processes
                                    .get_mut(key)
                                    .unwrap()
                                    .process_mut()
                                    .editor_pending()
                            }),
                        "editor remained installed during completion"
                    );
                    output
                        .borrow_mut()
                        .push(bytes);
                }))));
            install_editor(
                &core,
                key,
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                42,
                callback,
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    pane.record_exit_status(
                        processes
                            .get_mut(key)
                            .unwrap()
                            .process_mut(),
                        0,
                    );
                    assert!(
                        pane.flags()
                            .contains(
                                crate::mux::window::PaneFlags::STATUSREADY
                                    | crate::mux::window::PaneFlags::EXITED
                            ),
                        "wait status did not commit both exit flags"
                    );
                });

            // When
            finish_editor(&core, key);
            finish_editor(&core, key);

            // Then
            assert_eq!(*received.borrow(), [expected.to_vec()], "completion bytes or count changed");
            assert!(!path.exists(), "editor temporary file survived completion");
        }

        /// Given an editor without a successful child status, when it finishes, then its callback gets
        /// an empty replacement without opening its nonexistent file.
        #[test]
        fn failed_editor_delivers_an_empty_replacement() {
            // Given
            let core = crate::command::test_support::test_core();
            let received = Rc::new(RefCell::new(None));
            let output = Rc::clone(&received);
            let key = register_editor_pane(&core, pane::empty());
            install_editor(
                &core,
                key,
                Some(BString::from(b"/nonexistent/mux-editor")),
                42,
                Rc::new(RefCell::new(Some(probe::completion(move |_, bytes| {
                    *output.borrow_mut() = Some(bytes)
                })))),
            );

            // When
            finish_editor(&core, key);

            // Then
            assert_eq!(*received.borrow(), Some(Vec::new()), "failed editor did not complete empty");
        }

        /// Dropping a pathless handle does not cancel successful delivery; both stores are detached first.
        #[test]
        fn dropping_handle_alone_keeps_delivery_and_file_ownership() {
            let core = crate::command::test_support::test_core();
            let root = soma_test_harness::repo_root().join("_ref/tmp");
            let path = root.join(format!("editor-handle-delivery-{}.txt", std::process::id()));
            std::fs::write(&path, b"edited\0\xff").unwrap();
            let key = register_editor_pane(&core, pane::empty());
            let received = Rc::new(RefCell::new(Vec::new()));
            let output = Rc::clone(&received);
            let callback_path = path.clone();
            let callback: Rc<RefCell<Option<EditorContinuation>>> =
                Rc::new(RefCell::new(Some(probe::completion(move |server, bytes| {
                    assert!(callback_path.exists());
                    assert!(
                        !server
                            .mux()
                            .with_pane_process_mut(key, |record| record
                                .process()
                                .editor_pending())
                            .unwrap()
                    );
                    let ui = server.ui();
                    assert!(
                        ui.with_pane_ui_mut(key, |ui| ui.take_editor_completion())
                            .flatten()
                            .is_none()
                    );
                    output
                        .borrow_mut()
                        .push(bytes);
                }))));
            let handle = SpawnEditorState::new(42, Rc::clone(&callback));
            install_editor(
                &core,
                key,
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                42,
                callback,
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    registry
                        .pane_mut(key)
                        .unwrap()
                        .record_exit_status(
                            processes
                                .get_mut(key)
                                .unwrap()
                                .process_mut(),
                            0,
                        );
                });
            drop(handle);
            assert!(path.exists());
            finish_editor(&core, key);
            finish_editor(&core, key);
            assert_eq!(*received.borrow(), [b"edited\0\xff".to_vec()]);
            assert!(!path.exists());
        }

        /// A successful exit still delivers empty bytes when opening the replacement fails.
        #[test]
        fn unreadable_file_with_successful_status_delivers_empty_once() {
            let core = crate::command::test_support::test_core();
            let key = register_editor_pane(&core, pane::empty());
            let received = Rc::new(RefCell::new(Vec::new()));
            let output = Rc::clone(&received);
            install_editor(
                &core,
                key,
                Some(BString::from(b"/nonexistent/mux-editor")),
                42,
                Rc::new(RefCell::new(Some(probe::completion(move |_, bytes| {
                    output
                        .borrow_mut()
                        .push(bytes)
                })))),
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    registry
                        .pane_mut(key)
                        .unwrap()
                        .record_exit_status(
                            processes
                                .get_mut(key)
                                .unwrap()
                                .process_mut(),
                            0,
                        );
                });
            finish_editor(&core, key);
            finish_editor(&core, key);
            assert_eq!(*received.borrow(), [Vec::<u8>::new()]);
        }
    }

    mod environment_composition {
        use super::*;
        use crate::command::test_support::IoFixture;
        use crate::command::test_support::root::identify_environment;

        /// Given an unattached client's raw PATH, when spawn inherits it, then it overrides the request
        /// environment and preserves bytes. (Identify only stores `name=value` entries, so a client PATH is
        /// never a cleared entry.)
        #[test]
        fn unattached_client_path_overrides_request_environment() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let owner = crate::command::test_support::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = IoFixture::start(owner).unwrap();
            let client = crate::command::test_support::root::control::queued_client(core);
            let mut environment = Environment::default();
            environment.set(b"PATH", b"request", true);
            identify_environment(core, &mut driver, client, b"PATH=/bin/\xff\0");

            // When / Then
            inherit_spawn_path(&mut environment, core.command_borrow(), Some(client));
            assert_eq!(
                environment
                    .find(b"PATH")
                    .unwrap()
                    .value(),
                Some(BString::from(b"/bin/\xff"))
            );
            assert!(
                !environment
                    .find(b"PATH")
                    .unwrap()
                    .is_hidden()
            );
        }

        /// Given a missing client or PATH, when composing the spawn environment, then request PATH stays.
        #[test]
        fn absent_client_or_path_keeps_request_environment() {
            // Given
            let core = crate::command::test_support::test_core();
            let client = crate::command::test_support::root::control::queued_client(&core);
            let mut environment = Environment::default();
            environment.set(b"PATH", b"request", false);

            // When / Then
            for client in [None, Some(client)] {
                inherit_spawn_path(&mut environment, core.command_borrow(), client);
                assert_eq!(
                    environment
                        .find(b"PATH")
                        .unwrap()
                        .value(),
                    Some(BString::from(b"request"))
                );
            }
        }
    }

    #[test]
    fn command_preparation_preserves_raw_bytes_and_c_string_boundaries() {
        let arguments = [BString::from(b"printf"), BString::from(b"raw-\xff\0ignored")];
        let command = SpawnCommand::new(b"/bin/sh\0ignored", b"/cwd-\xfe\0ignored", &arguments);
        assert_eq!(
            command
                .shell
                .as_slice(),
            b"/bin/sh"
        );
        assert_eq!(
            command
                .cwd
                .as_slice(),
            b"/cwd-\xfe"
        );
        assert_eq!(command.argv[0].as_slice(), b"printf");
        assert_eq!(command.argv[1].as_slice(), b"raw-\xff");
        // The argv table prepared from these words (one NUL-terminated copy per word, then the terminal null) is
        // `PreparedArgv`'s contract, proven in `process/prepared_argv.rs`
        // (`raw_arguments_own_their_strings_and_terminal_null`) with the same raw words.
    }

    #[test]
    fn relative_cwd_keeps_empty_and_non_utf8_path_semantics() {
        assert_eq!(make_absolute_cwd(BString::default(), b"/base"), b"/base");
        assert_eq!(make_absolute_cwd(BString::from(b"cwd-\xff"), b"/base/"), b"/base//cwd-\xff");
    }
}
