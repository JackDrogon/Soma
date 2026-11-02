use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::rc::Rc;
use std::{env, io, mem};

use bstr::BString;
use rustix::pty::ptsname;
use rustix::termios::{Termios, Winsize};
use smallvec::SmallVec;
use soma_cell::geometry;
use soma_child::exec_signal_state::ExecSignalState;
use soma_child::prepared_argv::PreparedArgv;
use soma_child::prepared_environment::{PreparedEnvironment, PwdMode};
use soma_child::prepared_exec::{ChildExec, PreparedExec};
use soma_child::prepared_shell_argv0::PreparedShellArgv0;
use soma_child::pty_spawn::{PtySpawnData, fork_pty};
use soma_client::client_flags::ClientFlags;
use soma_client::client_view::server_client_get_cwd;
use soma_command::command_borrow::CommandBorrow;
use soma_command::queue::queues::CommandQueues;
use soma_config::options::option_owner::OptionOwner;
use soma_emulator::pane_screens;
use soma_emulator::screen::screen::ScreenMode;
use soma_environ::environment::Environment;
use soma_error::error::{Error, MuxError, Result, WinLinkIndexFormat};
use soma_events::payload::window_notifications::{
    SpawnPaneCreatedFacts, prepare_spawn_layout_changed, prepare_spawn_pane_created,
    prepare_spawn_window_created, prepare_spawn_window_linked, prepare_spawn_window_unlinked,
};
use soma_format::format_tree::FormatTree;
use soma_id::model_key::{ClientKey, LayoutNodeKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_id::pane_id::PaneId;
use soma_id::queue_item::QueueItemId;
use soma_language::command_words::cmd_stringify_words;
use soma_log::log_bytes::LogBytes;
use soma_log::logger::log_argv_bytes;
use soma_mux::mux_borrow::MuxBorrow;
use soma_mux::options::option_views::OptionViews;
use soma_mux::session::session::Session;
use soma_mux::spawn::flags::SpawnFlags;
use soma_mux::window::pane::Pane;
use soma_mux::window::win_link::WinLink;
use soma_mux::{environment, layout, window};
use soma_pane_process::pane_process::PaneProcess;
use soma_platform::shell::checkshell;
use soma_resource::kind::Pty;
use soma_runtime::stream::pty_stream::PtyStream;
use soma_server::layout_fix::{self, resize_pane};
use soma_server::pane_create::add_pane;
use soma_server::server_actions::ServerActions;
use soma_server::window_resizes::default_window_size;
use soma_server::{event_dispatch, pane_mode, pane_selection, session_groups, session_links, window_lifecycle};
use soma_text::c_string::c_string_bytes;
use soma_ui::redraw::window_border::WindowBorder;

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
    pub(crate) fn cwd(&self) -> Option<&BString> {
        self.cwd
            .as_ref()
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
    pub fn new(session: Option<&Session>) -> Self {
        let mut context = Self::default();
        context.set_session(session);
        context
    }

    /// Records placement in the target window's layout tree; `None` requests initial layout setup.
    pub fn set_layout_cell(&mut self, cell: Option<LayoutNodeKey>) {
        self.layout_cell = cell;
    }

    /// Transfers an explicit window name into the request; `None` leaves naming to spawn defaults.
    pub fn set_name(&mut self, name: Option<BString>) {
        self.name = name;
    }

    /// Records the requested window index; `None` requests automatic placement at spawn time.
    pub fn set_index(&mut self, index: Option<i32>) {
        self.index = index;
    }

    /// Transfers raw cwd bytes into the request; absent cwd uses the existing spawn inheritance rules.
    pub fn set_cwd(&mut self, cwd: Option<BString>) {
        self.cwd = cwd;
    }

    /// Replaces the complete spawn policy before creation/respawn consumes the request.
    pub fn set_flags(&mut self, flags: SpawnFlags) {
        self.flags = flags;
    }

    /// Adds spawn policies without discarding flags selected by earlier request preparation.
    pub fn insert_flags(&mut self, flags: SpawnFlags) {
        self.flags
            .insert(flags);
    }

    /// Applies environment words in request order, including unset entries.
    /// Mirrors `spawn_context` environment setup; later values replace earlier ones.
    pub fn add_environment<'a>(&mut self, words: impl IntoIterator<Item = &'a [u8]>) {
        for word in words {
            self.environment
                .put(word, false);
        }
    }

    /// Replaces owned argv with raw words in request order, preserving empty words.
    /// `reservation` is the producer's original slot count before absent values are skipped.
    /// Spawning later chooses the default command or moves these words into the pane.
    pub fn set_arguments<'a>(&mut self, reservation: usize, words: impl IntoIterator<Item = &'a [u8]>) {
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
        let mut child = environment::child_environment(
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
        soma_log::log_debug!("{from}: name={}, flags={:#x}", LogBytes::new(name), self.flags);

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
                soma_log::log_debug!(
                    "{from}: s=${session_id} wl={} wp0=%{} idx={}",
                    window_index,
                    pane_id,
                    index
                )
            }
            (Some(window_index), None) => {
                soma_log::log_debug!("{from}: s=${session_id} wl={} wp0=none idx={}", window_index, index)
            }
            (None, Some(pane_id)) => {
                soma_log::log_debug!("{from}: s=${session_id} wl=none wp0=%{} idx={}", pane_id, index)
            }
            (None, None) => soma_log::log_debug!("{from}: s=${session_id} wl=none wp0=none idx={}", index),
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
        event_dispatch::fire(command.server(), notification);
    }
}
use soma_platform::defaults::{PATH_BSHELL, PATH_DEFPATH};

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
pub fn spawn_window(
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
            window_lifecycle::remove_link(command.server(), winlink_key, None);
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
        event_dispatch::fire(command.server(), prepare_spawn_window_created(command.mux(), window_key));
        event_dispatch::fire(command.server(), prepare_spawn_window_linked(command.mux(), winlink_key));
    }
    session_groups::synchronize_from(command.server(), session_key);
    Ok(winlink_key)
}

/// Checks the retained pane before `spawn_window()` tears down any layout or other panes.
/// PTY handles must already be dropped by the lifecycle pass.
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
        if !flags.contains(SpawnFlags::KILL)
            && window
                .pane_keys()
                .any(|key| {
                    processes
                        .streams()
                        .get(key)
                        .is_some_and(|io| io.has_live_pty())
                })
        {
            return Err(MuxError::WindowActive {
                session: session
                    .name()
                    .to_owned(),
                index: winlink.index(),
            }
            .into());
        }
        // The first pane is the one respawned and keeps its pipe (C `spawn_window()` respawns `wp0`); every other
        // stream handle must have been dropped by the window's lifecycle pass.
        if window
            .pane_keys()
            .enumerate()
            .any(|(index, key)| {
                processes
                    .get(key)
                    .is_some_and(|record| {
                        let io = record.io();
                        io.pty()
                            .is_some()
                            || (index > 0
                                && io
                                    .pipe()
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
    layout::layout_tree::LayoutTree::clear_pane_cells(command.mux(), &detached_panes);
    window_lifecycle::destroy_panes(command.server(), window_key);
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
    pane_selection::set_active_pane(command.server(), window_key, retained_key, false);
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
    event_dispatch::fire(command.server(), prepare_spawn_window_unlinked(command.mux(), link));
    command
        .mux()
        .with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .remove_history(session_key, link)
        });
    window_lifecycle::remove_link(command.server(), link, None);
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
    let window_key =
        window_lifecycle::create_window(command.server(), size.width, size.height, size.xpixel, size.ypixel);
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
    window_lifecycle::set_link_window(command.server(), winlink_key, window_key);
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
        let name = window::windows::Windows::default_name(input, window_key);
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
pub fn spawn_pane(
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
        event_dispatch::fire(command.server(), prepare_spawn_layout_changed(command.mux(), target.window));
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
/// Returns active first unless kill is set, then rejects any PTY handle awaiting the lifecycle pass.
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
    // Only the PTY handle must have been dropped: a respawned pane keeps its pipe (C `spawn_pane()`).
    let (has_descriptor, close_pending) = input
        .with_pane_process(pane_key, |record| {
            let pane = record.io();
            (
                pane.has_live_pty(),
                pane.pty()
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
    pane_mode::reset_all(command.server(), pane_key);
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
        soma_control::control_clients::ControlClients::new(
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
                .remove_flags(window::flags::PaneFlags::STATUSREADY | window::flags::PaneFlags::STATUSDRAWN);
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
                .contains(window::flags::WindowFlags::ZOOMED);
            let pane = registry
                .pane_mut(pane_key)
                .expect("spawn pane is live");
            if flags.contains(SpawnFlags::FLOATOVERZOOM) {
                pane.insert_flags(window::flags::PaneFlags::FLOATOVERZOOM);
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
            .processes_mut()
            .get_mut(pane_key)
            .expect("spawn pane process is live");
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
            soma_log::log_debug!("spawn_pane: shell={}", LogBytes::new(shell));
            let command = SpawnCommand::new(shell, cwd, pane.argv());
            if !pane
                .argv()
                .is_empty()
            {
                soma_log::log_debug!(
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
    soma_log::log_debug!(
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

/// Debug-logs every named variable that has a value as `<prefix>NAME=value`,
/// hidden ones included; the log escapes the raw bytes.
fn log_environment(environment: &Environment, prefix: &str) {
    for variable in environment.entries() {
        let Some(value) = variable.value() else {
            continue;
        };
        let name = variable.name();
        if name.is_empty() {
            continue;
        }
        soma_log::log_debug!("{prefix}{}={}", LogBytes::new(name), LogBytes::new(&value),);
    }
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
        window::windows::Windows::new(command.mux()).redraw_active_switch(window_key, pane_key);
        pane_selection::set_active_pane(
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
            pane_selection::set_active_pane(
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
                .remove_flags(window::flags::PaneFlags::EXITED);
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
            process.set_pid(None);
            process.set_tty(BString::default());
        })
        .expect("spawn pane process is live");
    input.with_registry_and_screens_mut(|registry, screens| {
        let pane = registry
            .pane_mut(pane_key)
            .expect("spawn pane is live");
        pane.insert_flags(window::flags::PaneFlags::EMPTY);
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
                .remove_flags(window::flags::PaneFlags::EMPTY);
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
        .options(OptionOwner::Global)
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
    let pane_spawn_data = PtySpawnData {
        exec: ChildExec::borrowed(&prepared_exec),
        session_termios: setup
            .session_termios
            .as_ref(),
        backspace,
        signal_state,
    };
    // Step 2: fork only after every child input is prepared; failed forks retain C's cleanup order.
    let forked = fork_pty(setup.size, &pane_spawn_data);
    let (pid, master) = match forked {
        Ok(spawned) => spawned,
        Err(error) => {
            let error = failed_pane_process(command, setup, error);
            signal_state.restore_mask();
            return Err(error);
        }
    };
    // Step 3: publish pid/TTY before restoring cwd; prepared storage drops before the caller unmasks signals.
    let tty_name =
        ptsname(&master, Vec::new()).unwrap_or_else(|error| soma_log::fatal!(error, "ptsname failed"));
    let tty = BString::from(tty_name.into_bytes());
    command
        .mux()
        .with_pane_process_mut(pane_key, |pane| {
            let pane = pane.process_mut();
            pane.set_pid(Some(pid));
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
        let saved = env::current_dir()
            .ok()
            .map(|path| {
                path.into_os_string()
                    .into_vec()
            });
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
        if env::set_current_dir(OsStr::from_bytes(cwd)).is_ok() {
            return Some(cwd);
        }
        if self
            .home
            .as_ref()
            .map(|home| home.as_slice())
            .is_some_and(|home| env::set_current_dir(OsStr::from_bytes(home)).is_ok())
        {
            return self
                .home
                .as_ref()
                .map(|home| home.as_slice());
        }
        if env::set_current_dir("/").is_ok() {
            Some(b"/")
        } else {
            None
        }
    }

    /// Restores saved cwd, home, then root only after a successful fork changed directory.
    fn restore(&self) {
        if env::set_current_dir(OsStr::from_bytes(
            self.saved
                .as_slice(),
        ))
        .is_err()
            && self
                .home
                .as_ref()
                .map(|home| home.as_slice())
                .is_none_or(|home| env::set_current_dir(OsStr::from_bytes(home)).is_err())
        {
            let _ = env::set_current_dir("/");
        }
    }
}

/// Clears failed spawn pid before tracing and removes only newly allocated panes, as C `spawn_pane()`.
/// The caller restores the signal mask after cleanup; respawn retains the existing pane identity.
/// # Panics
/// The failed pane's process record must still be registered.
fn failed_pane_process(command: CommandBorrow<'_>, setup: &PaneProcessSetup, error: io::Error) -> Error {
    command
        .mux()
        .with_pane_process_mut(setup.pane, |record| {
            record
                .process_mut()
                .set_pid(None)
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
        pane_selection::remove_pane(command.server(), setup.window, setup.pane);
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
            if let Some(io) = processes
                .streams_mut()
                .get_mut(key)
            {
                io.reset_output_offsets();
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

/// Installs PTY handle and parser ownership together after fork restores the signal mask.
/// Port of the `window_pane_set_event()` phase of `spawn_pane()`; notifications follow all releases.
///
/// # Panics
/// The spawned pane and both companions must remain registered.
fn install_spawn_event(command: CommandBorrow<'_>, key: PaneKey, descriptor: Option<OwnedFd>) {
    let streams = command
        .mux()
        .streams();
    let pty = descriptor.and_then(|descriptor| match PtyStream::new(descriptor) {
        Ok(stream) => Some(
            streams
                .io()
                .open::<Pty>(Box::new(stream)),
        ),
        Err(error) => {
            soma_log::log_debug!("failed to open pane PTY stream: {error}");
            None
        }
    });
    let previous = command
        .mux()
        .with_registry_and_pane_process_and_screens_mut(|models, processes, records| {
            let pane = models
                .pane_mut(key)
                .expect("spawn pane is live");
            let io = processes
                .streams_mut()
                .get_mut(key)
                .expect("spawn pane process is live");
            let screens = records
                .get_mut(key)
                .expect("spawn pane screens are live");
            command
                .server()
                .with_input(None, |input| pane.set_event(input, io, screens, pty, streams.gates()))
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
fn spawn_winsize(screens: &pane_screens::PaneScreens, pixels: geometry::Size) -> Winsize {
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
    use std::cell::RefCell;
    use std::rc::Rc;

    use bstr::ByteSlice;
    use soma_cell::geometry::Size;
    use soma_error::error::Message;
    use soma_server::editor_file::EditorFile;
    use soma_server::pane_editor;
    use soma_ui::pane::editor_completion::EditorContinuation;

    use super::super::editor::spawn_editor;
    use super::*;
    use crate::spawn;
    use crate::test_fixtures::CommandFixture;

    /// Installs paired file/completion ownership using the same short-store stages as production.
    fn install_editor(
        core: &CommandFixture,
        key: PaneKey,
        path: Option<BString>,
        pid: Option<u32>,
        callback: Rc<RefCell<Option<EditorContinuation>>>,
    ) {
        let replaced = core
            .server_borrow()
            .state()
            .pane_editors()
            .install(key, Box::new(EditorFile::new(path, pid)));
        drop(replaced);
        let replaced = core
            .ui_borrow()
            .with_pane_ui_mut(key, |ui| ui.install_editor_completion(callback))
            .unwrap();
        drop(replaced);
    }

    /// Runs the same immediate server-to-command handoff as child-exit dispatch.
    fn finish_editor(core: &CommandFixture, pane: PaneKey) {
        if let Some(delivery) = pane_editor::finish_editor(core.server_borrow(), pane) {
            spawn::editor::deliver_editor(core.command_borrow(), delivery);
        }
    }

    mod request_arguments {
        use soma_language::arg_string::ArgString;
        use soma_language::arg_value::ArgValue;
        use soma_language::args::Args;
        use soma_language::argument_parse_spec::ArgumentParseSpec;

        use super::*;

        /// Given raw positional words, when arguments are replaced, then bytes and empty words survive without stale words.
        #[test]
        fn replacing_arguments_keeps_raw_and_empty_words() {
            use std::iter;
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
            context.set_arguments(arguments.count(), iter::empty());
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
        use soma_events::event_registry::SinkKind;
        use soma_events::events::Events;
        use soma_events::payload::notification::Notification;
        use soma_mux::window::windows::Windows;
        use soma_server::event_dispatch::SinkExecutor;
        use soma_server::server_borrow::ServerBorrow;
        use soma_server::{event_dispatch, layout_fix};

        use super::*;
        use crate::test_fixtures;
        use crate::test_fixtures::mock;
        use crate::test_fixtures::root::{self, PaneFixture, clients};

        static PANE_SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe_pane,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );
        static WINDOW_SINKS: SinkExecutor = SinkExecutor::new(
            event_dispatch::control,
            observe_window,
            event_dispatch::hook_monitor,
            event_dispatch::wait_for,
        );

        fn observed_context(sinks: &'static SinkExecutor) -> (Rc<CommandFixture>, SpawnContext) {
            let core = Rc::new(CommandFixture::with_tables(&mock::EXECUTOR, sinks));
            test_fixtures::initialize_options(core.mux_borrow());
            let pane = root::pane(
                &core,
                Size {
                    width: 20,
                    height: 5,
                },
            );
            let window = core
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .pane(pane)
                        .unwrap()
                        .window_key()
                        .unwrap()
                });
            layout_fix::init(core.server_borrow(), window, pane);
            let session = clients::session(&core, b"spawn-observer");
            let link = session_links::attach(core.server_borrow(), session, window, 0).unwrap();
            session_links::set_current(core.server_borrow(), session, Some(link));
            (
                core,
                SpawnContext {
                    session: Some(session),
                    winlink: Some(link),
                    pane: Some(pane),
                    ..Default::default()
                },
            )
        }

        fn record_notification(server: ServerBorrow<'_>, notification: &Notification) {
            server
                .ui()
                .message_log()
                .add(
                    server
                        .clients()
                        .options(),
                    |out| {
                        out.bytes(b"spawn-observe:");
                        out.bytes(notification.name());
                    },
                );
        }

        fn observed_names(core: &CommandFixture) -> Vec<Vec<u8>> {
            let messages = core
                .ui_borrow()
                .message_log()
                .newest_first();
            messages
                .iter()
                .rev()
                .filter_map(|message| {
                    message
                        .text
                        .strip_prefix(b"spawn-observe:")
                        .map(<[u8]>::to_vec)
                })
                .collect()
        }

        fn observe_pane(server: ServerBorrow<'_>, notification: &Notification) {
            let window = notification
                .data()
                .window_key(b"window")
                .unwrap();
            server
                .mux()
                .with_registry_and_pane_process(|registry, processes| {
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
                    assert_eq!(
                        window.active_key(),
                        (notification.name() == b"window-layout-changed").then_some(key)
                    );
                    let process = processes
                        .processes()
                        .get(key)
                        .unwrap();
                    assert_eq!(process.pid(), None);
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
            record_notification(server, notification);
        }

        fn observe_window(server: ServerBorrow<'_>, notification: &Notification) {
            assert!(
                !Windows::new(server.mux())
                    .keys()
                    .is_empty(),
                "event lost its model root"
            );
            record_notification(server, notification);
        }

        /// Creation publishes initialized process/layout state before selecting the pane and reporting layout change.
        #[test]
        fn pane_created_precedes_selection_and_layout_notification() {
            use soma_runtime::runtime_startup;
            use soma_server::window_lifecycle;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let (owner, mut context) = observed_context(&PANE_SINKS);
            let core = &owner;
            let session = context
                .session_key()
                .unwrap();
            let window = window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
            let link = session_links::attach(core.server_borrow(), session, window, 1).unwrap();
            context.winlink = Some(link);
            context.pane = None;
            context.flags = SpawnFlags::EMPTY;
            let mut sinks = Vec::new();
            for name in [b"pane-created".as_slice(), b"window-layout-changed"] {
                sinks.push(
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(name, SinkKind::HookEvent),
                );
            }

            spawn_pane(core.command_borrow(), &mut context, None, None).unwrap();

            assert_eq!(observed_names(core), [b"pane-created".to_vec(), b"window-layout-changed".to_vec()]);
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
            use std::os::unix::net;

            use soma_runtime::runtime_startup;

            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            let key = fixture.pane();
            let (descriptor, _peer) = net::UnixStream::pair().unwrap();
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
            let pty = mux
                .with_pane_process_mut(key, |record| {
                    record
                        .io_mut()
                        .take_pty(
                            mux.streams()
                                .gates(),
                        )
                })
                .unwrap();
            drop(pty);
            assert_eq!(spawn_pane(core.command_borrow(), &mut context, None, None).unwrap(), key);
        }

        /// Respawn retains its screen record across parser replacement after inherited/overridden settings change.
        #[test]
        fn respawn_keeps_current_emulator_settings_and_screen_record() {
            use std::ptr;

            use soma_runtime::runtime_startup;
            use soma_server::option_changes::OptionChanges;
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                OptionChanges::new(core.server_borrow()).push(name);
            }
            mux.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.options_mut()
                    .set_number(b"cursor-style", 3);
            });
            OptionChanges::new(core.server_borrow()).push(b"cursor-style");
            let address = mux
                .screens()
                .with_pane(key, ptr::from_ref)
                .unwrap();
            let mut context = context_for(&fixture);
            context.flags = SpawnFlags::RESPAWN | SpawnFlags::EMPTY;

            // A pane still holding its PTY handle is "still active"; respawn needs it dropped first.
            let pty = mux
                .with_pane_process_mut(key, |record| {
                    let process = record.process_mut();
                    process.set_shell(b"/bin/sh".into());
                    process.set_cwd(b"/".into());
                    record
                        .io_mut()
                        .take_pty(
                            mux.streams()
                                .gates(),
                        )
                })
                .unwrap();
            drop(pty);

            assert_eq!(spawn_pane(core.command_borrow(), &mut context, None, None).unwrap(), key);

            mux.screens()
                .with_pane(key, |screens| {
                    assert_eq!(ptr::from_ref(screens), address);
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

            install_spawn_event(core.command_borrow(), fixture.pane(), None);

            assert_eq!(
                core.ui_borrow()
                    .emulator()
                    .with_input_parser(old, |_| ()),
                None
            );
            let current = screens
                .with_pane(fixture.pane(), |screens| screens.input_parser_owner())
                .unwrap()
                .unwrap();
            assert_ne!(current, old);
            assert!(
                core.ui_borrow()
                    .emulator()
                    .with_input_parser(current, |_| ())
                    .is_some()
            );
        }

        /// Old pane state is reset before PaneCreated without replacing the pane identity.
        #[test]
        fn empty_respawn_resets_old_state_before_pane_created_without_changing_identity() {
            use soma_cell::geometry::Point;
            use soma_control::control_clients::ControlClients;
            use soma_mux::window::flags::PaneFlags;
            use soma_queue::queue_owner::QueueOwner;
            use soma_runtime::runtime_startup;
            use soma_server::pane_mode;
            use soma_ui::mode::copy::mode::{WINDOW_VIEW_MODE, window_copy_view_init};
            use soma_ui::mode::descriptor::ModeInitArgs;

            use crate::test_fixtures::release_command_item;
            use crate::test_fixtures::root::control;

            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                event_dispatch::hook_event,
                event_dispatch::hook_monitor,
                |server, event, observer| {
                    let client = server
                        .clients()
                        .queue()
                        .with_item(observer, |item| {
                            item.client()
                                .unwrap()
                        });
                    let window = event
                        .data()
                        .window_key(b"window")
                        .unwrap();
                    let key = server
                        .mux()
                        .with_registry(|registry| {
                            registry
                                .window(window)
                                .unwrap()
                                .panes()[0]
                        });
                    let id = server
                        .mux()
                        .with_registry(|registry| {
                            registry
                                .pane(key)
                                .unwrap()
                                .id()
                        });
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
                        assert_eq!(
                            pane.id()
                                .to_string()
                                .as_bytes(),
                            server
                                .formats()
                                .options(OptionOwner::Global)
                                .string(b"@respawn-id")
                                .as_slice()
                        );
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
                        assert!(
                            screen
                                .input_parser_owner()
                                .is_some()
                        );
                        assert_ne!(
                            format!(
                                "{:?}",
                                screen
                                    .input_parser_owner()
                                    .unwrap()
                            )
                            .as_bytes(),
                            server
                                .formats()
                                .options(OptionOwner::Global)
                                .string(b"@old-parser")
                                .as_slice()
                        );
                        let io = processes
                            .streams()
                            .get(key)
                            .unwrap();
                        assert_eq!(
                            io.output_offset()
                                .used(),
                            0
                        );
                        assert_eq!(
                            io.pipe_offset()
                                .used(),
                            0
                        );
                        assert_eq!(io.base_offset(), 0);
                        assert!(
                            !pane
                                .flags()
                                .intersects(PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN)
                        );
                    });
                    assert_eq!(
                        ControlClients::new(server.control())
                            .context(client)
                            .pane_offset(id)
                            .offset
                            .unwrap()
                            .used(),
                        0
                    );
                    server
                        .mux()
                        .globals()
                        .global_options()
                        .borrow_mut()
                        .set_string(b"@respawn-observed", b"yes", false);
                },
            );
            let (owner, mut context) = observed_context(&SINKS);
            let core = &owner;
            let key = context
                .pane_key()
                .unwrap();
            context.flags = SpawnFlags::RESPAWN | SpawnFlags::EMPTY;
            // The old pane owns a parser, as a spawned pane does, so respawn has one to replace.
            install_spawn_event(core.command_borrow(), key, None);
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
                    .processes_mut()
                    .get_mut(key)
                    .unwrap();
                process.set_shell(BString::from(b"/bin/sh"));
                process.set_cwd(BString::from(b"/"));
                process.set_pid(Some(12345));
                process.set_tty(BString::from(b"/dev/pts/old"));
                screen
                    .base_mut()
                    .set_cursor_x(7);
                processes
                    .streams_mut()
                    .get_mut(key)
                    .unwrap()
                    .output_offset_mut()
                    .set_used(17);
                processes
                    .streams_mut()
                    .get_mut(key)
                    .unwrap()
                    .set_base_offset(23);
                pane.insert_flags(PaneFlags::STATUSREADY | PaneFlags::STATUSDRAWN);
                (
                    pane.id(),
                    screen
                        .input_parser_owner()
                        .unwrap(),
                )
            });
            let client = control::queued_client(core);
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
            core.mux_borrow()
                .globals()
                .global_options()
                .borrow_mut()
                .set_string(
                    b"@respawn-id",
                    id.to_string()
                        .as_bytes(),
                    false,
                );
            core.mux_borrow()
                .globals()
                .global_options()
                .borrow_mut()
                .set_string(b"@old-parser", format!("{old_parser:?}").as_bytes(), false);
            assert!(pane_mode::enter(
                core.server_borrow(),
                key,
                None,
                &WINDOW_VIEW_MODE,
                window_copy_view_init,
                ModeInitArgs {
                    item: None,
                    target: None,
                    arguments: None
                },
                false,
            ));
            let observer = core
                .client_borrow()
                .admission()
                .append(Some(client), test_fixtures::empty_command(core.client_borrow()));
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(b"pane-created", SinkKind::WaitFor(observer));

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
                    None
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
                core.options(OptionOwner::Global)
                    .string(b"@respawn-observed"),
                b"yes"
            );
            assert_eq!(
                core.ui_borrow()
                    .emulator()
                    .with_input_parser(old_parser, |_| ()),
                None
            );
            assert_eq!(
                mux.with_registry(|registry| registry
                    .pane(key)
                    .unwrap()
                    .id()),
                id
            );
            let queue = core
                .client_borrow()
                .queue();
            queue.with_queue(QueueOwner::Client(client), |order| order.remove(observer));
            release_command_item(core.command_borrow(), queue.remove_item(observer));
        }

        /// Empty window respawn restores the first pane after removing the other panes and rebuilding layout.
        #[test]
        fn empty_window_respawn_retains_first_pane_after_layout_clear_and_other_pane_cleanup() {
            use soma_cell::geometry::Size;
            use soma_id::resolved_target::ResolvedTarget;
            use soma_mux::window::flags::PaneFlags;
            use soma_queue::queue_owner::QueueOwner;
            use soma_runtime::runtime_startup;

            use crate::test_fixtures::release_command_item;

            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            static SINKS: SinkExecutor = SinkExecutor::new(
                event_dispatch::control,
                event_dispatch::hook_event,
                event_dispatch::hook_monitor,
                |server, event, observer| {
                    let window = event
                        .data()
                        .window_key(b"window")
                        .unwrap();
                    let (second, third) = server
                        .clients()
                        .queue()
                        .with_item(observer, |item| {
                            (
                                item.source()
                                    .pane
                                    .unwrap(),
                                item.target()
                                    .pane
                                    .unwrap(),
                            )
                        });
                    server
                        .mux()
                        .with_registry(|registry| {
                            let window = registry
                                .window(window)
                                .unwrap();
                            let first = window.panes()[0];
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
                            assert!(
                                !pane
                                    .flags()
                                    .contains(PaneFlags::DESTROYED)
                            );
                            assert_eq!(
                                pane.id()
                                    .to_string()
                                    .as_bytes(),
                                server
                                    .formats()
                                    .options(OptionOwner::Global)
                                    .string(b"@first-id")
                                    .as_slice()
                            );
                            assert_eq!(
                                pane.size(),
                                Size {
                                    width: 40,
                                    height: 10
                                }
                            );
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
                    server
                        .mux()
                        .globals()
                        .global_options()
                        .borrow_mut()
                        .set_string(b"@window-respawn-observed", b"yes", false);
                },
            );
            let (owner, mut context) = observed_context(&SINKS);
            let core = &owner;
            let first = context
                .pane_key()
                .unwrap();
            context.flags = SpawnFlags::RESPAWN | SpawnFlags::EMPTY | SpawnFlags::DETACHED;
            let (window, id) = core
                .mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(first)
                        .unwrap();
                    let process = processes
                        .processes_mut()
                        .get_mut(first)
                        .unwrap();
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
            Windows::new(core.mux_borrow()).commit_size(window, size, None, None);
            core.mux_borrow()
                .with_registry_mut(|registry| {
                    let window = registry
                        .window_mut(window)
                        .unwrap();
                    window.set_active(Some(third));
                    assert!(
                        window
                            .layout_root()
                            .is_some()
                    );
                });
            core.mux_borrow()
                .globals()
                .global_options()
                .borrow_mut()
                .set_string(
                    b"@first-id",
                    id.to_string()
                        .as_bytes(),
                    false,
                );
            let observer = core
                .client_borrow()
                .admission()
                .append(None, test_fixtures::empty_command(core.client_borrow()));
            core.client_borrow()
                .queue()
                .with_item_mut(observer, |item| {
                    item.set_source(ResolvedTarget {
                        pane: Some(second),
                        ..ResolvedTarget::ZEROED
                    });
                    item.set_target(ResolvedTarget {
                        pane: Some(third),
                        ..ResolvedTarget::ZEROED
                    });
                });
            let sink = Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(b"pane-created", SinkKind::WaitFor(observer));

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
                core.options(OptionOwner::Global)
                    .string(b"@window-respawn-observed"),
                b"yes"
            );
            assert_eq!(
                core.mux_borrow()
                    .with_registry(|registry| registry
                        .pane(first)
                        .unwrap()
                        .id()),
                id
            );
            let queue = core
                .client_borrow()
                .queue();
            queue.with_queue(QueueOwner::Global, |order| order.remove(observer));
            release_command_item(core.command_borrow(), queue.remove_item(observer));
        }

        /// Given a preblocked signal, when an empty pane is spawned, then the exact mask is restored.
        #[test]
        fn empty_pane_spawn_restores_the_callers_signal_mask() {
            use nix::sys::signal::{SigSet, SigmaskHow, Signal, sigprocmask};
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let core = fixture.core();
            core.mux_borrow()
                .with_pane_process_mut(fixture.pane(), |record| {
                    // The input fixture's reply stream is not a running pane process.
                    drop(
                        record
                            .io_mut()
                            .take_pty(
                                core.mux_borrow()
                                    .streams()
                                    .gates(),
                            ),
                    );
                    let pane = record.process_mut();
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
            use soma_runtime::runtime_startup;
            use soma_server::window_lifecycle;

            let runtime = runtime_startup::build_current_thread().unwrap();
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
                let window = window_lifecycle::create_window(core.server_borrow(), 80, 24, 0, 0);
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
            use soma_mux::window;
            use tokio::runtime;
            // Given
            let runtime = runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let (owner, mut context) = observed_context(&WINDOW_SINKS);
            let core = &owner;
            let original_link = context.winlink;
            context.winlink = None;
            context.pane = None;
            context.name = Some(BString::from(b"window-\xff"));
            context.argv = vec![BString::from(b"command-\xfe\0stored")];
            context.cwd = Some(BString::from(b"/cwd-\xff\0ignored"));
            context.set_index(Some(1));
            context.flags = SpawnFlags::EMPTY | SpawnFlags::DETACHED;
            let mut sinks = Vec::new();
            for name in [b"pane-created".as_slice(), b"window-created", b"window-linked"] {
                sinks.push(
                    Events::new(
                        core.events_borrow()
                            .dispatch(),
                    )
                    .add_sink(name, SinkKind::HookEvent),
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
                    .processes()
                    .get(pane_key)
                    .unwrap();
                assert_eq!(process.argv(), [BString::from(b"command-\xfe\0stored")], "stored argv changed");
                assert_eq!(
                    process
                        .cwd()
                        .unwrap(),
                    b"/cwd-\xff",
                    "cwd crossed its NUL boundary"
                );
                assert!(
                    !processes
                        .get(pane_key)
                        .unwrap()
                        .io()
                        .has_live_pty(),
                    "empty pane acquired a PTY"
                );
                assert!(
                    pane.flags()
                        .contains(window::flags::PaneFlags::EMPTY),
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
                observed_names(core),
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
                    .streams_mut()
                    .get_mut(pane_key)
                    .unwrap()
                    .output_offset_mut()
                    .set_used(17);
                processes
                    .streams_mut()
                    .get_mut(pane_key)
                    .unwrap()
                    .set_base_offset(23);
                pane.insert_flags(window::flags::PaneFlags::STATUSREADY | window::flags::PaneFlags::STATUSDRAWN);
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
                            window::flags::PaneFlags::STATUSREADY | window::flags::PaneFlags::STATUSDRAWN,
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
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                });
            assert_eq!(
                Windows::new(
                    fixture
                        .core()
                        .mux_borrow()
                )
                .keys()
                .len(),
                1,
                "failed spawn created a window"
            );
        }

        /// Given occupied indices, when no index is requested, then the first free index at the base is used.
        #[test]
        fn next_free_index_respects_the_base_and_skips_occupied_slots() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
                });
            assert_eq!(
                Windows::new(core.mux_borrow())
                    .keys()
                    .len(),
                1,
                "kill retained the old window"
            );
        }

        /// Given an invalid modal request or an existing modal pane, when spawning, then both guards
        /// return the original result before creating a pane or invoking an editor callback.
        #[test]
        fn modal_guards_prevent_effects() {
            use soma_runtime::runtime_startup;
            // Given
            let runtime = runtime_startup::build_current_thread().unwrap();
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
        use std::os::unix::ffi::OsStrExt;
        use std::rc::Weak;

        use soma_ui::pane::editor_completion::{BufferEditState, SpawnEditorState, spawn_cancel_editor};

        use super::*;
        use crate::spawn::editor;

        /// Uses a real buffer destination so successful output traverses command-side delivery.
        fn buffer_completion(core: &CommandFixture) -> Rc<RefCell<Option<EditorContinuation>>> {
            let buffers = core
                .format_borrow()
                .buffers();
            let mutation = buffers
                .prepare_set(
                    0,
                    core.mux_borrow()
                        .widths(),
                    b"original\n".to_vec(),
                    Some(b"edited"),
                )
                .unwrap();
            let _ = buffers
                .commit(mutation)
                .unwrap();
            let order = buffers
                .get(b"edited")
                .unwrap()
                .order();
            // The pane and cancellation handle share the one-shot completion slot; no mode is kept alive.
            Rc::new(RefCell::new(Some(EditorContinuation::BufferEdit(BufferEditState {
                mode: Weak::new(),
                name: BString::from("edited"),
                order,
            }))))
        }

        /// Completion returns after both stores are released, allowing immediate mutable reentry.
        fn assert_editor_detached(core: &CommandFixture, pane: PaneKey) {
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    assert!(
                        registry
                            .pane_mut(pane)
                            .is_some()
                    );
                    assert!(
                        processes
                            .get_mut(pane)
                            .is_some()
                    );
                });
            assert!(
                !core
                    .server_borrow()
                    .state()
                    .pane_editors()
                    .is_pending(pane)
            );
            let completion = core
                .ui_borrow()
                .with_pane_ui_mut(pane, |ui| ui.take_editor_completion())
                .flatten();
            assert!(completion.is_none());
            assert!(pane_editor::finish_editor(core.server_borrow(), pane).is_none());
        }

        /// Registers model, process and presentation owners for editor fixtures.
        fn register_editor_pane(core: &CommandFixture) -> PaneKey {
            use crate::test_fixtures;
            use crate::test_fixtures::root;
            test_fixtures::initialize_options(core.mux_borrow());
            root::pane(
                core,
                Size {
                    width: 20,
                    height: 5,
                },
            )
        }

        /// Given a successful editor, when completion is delivered, then its file exists until delivery returns.
        #[test]
        fn successful_editor_delivers_before_unlink() {
            use std::{fs, process};

            use soma_test_harness::child_test;

            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let root = child_test::repo_root().join("_ref/tmp");
            fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("editor-delivery-success-{}.txt", process::id()));
            fs::write(&path, b"edited\0\xff").unwrap();
            let key = register_editor_pane(&core);
            install_editor(
                &core,
                key,
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                Some(42),
                buffer_completion(&core),
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    let process = processes
                        .processes_mut()
                        .get_mut(key)
                        .unwrap();
                    process.record_exit_status(0);
                    pane.mark_exit_status_ready();
                });

            // When
            let delivery = pane_editor::finish_editor(core.server_borrow(), key).unwrap();
            assert_eq!(delivery.bytes, b"edited\0\xff");
            assert!(path.exists(), "delivery retains the file");
            assert_editor_detached(&core, key);
            editor::deliver_editor(core.command_borrow(), delivery);

            // Then
            assert!(!path.exists());
            let buffers = core
                .format_borrow()
                .buffers();
            assert_eq!(
                buffers
                    .get(b"edited")
                    .unwrap()
                    .data(),
                b"edited\0\xff"
            );
            assert_editor_detached(&core, key);
        }

        /// Failed output consumes the continuation and unlinks its file without changing the destination.
        #[test]
        fn failed_editor_releases_empty_output_and_unlinks() {
            use std::{fs, process};

            use soma_test_harness::child_test;

            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let root = child_test::repo_root().join("_ref/tmp");
            fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("editor-delivery-failure-{}.txt", process::id()));
            fs::write(&path, b"must not be delivered").unwrap();
            let key = register_editor_pane(&core);
            let callback = buffer_completion(&core);
            install_editor(
                &core,
                key,
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                Some(42),
                Rc::clone(&callback),
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    let process = processes
                        .processes_mut()
                        .get_mut(key)
                        .unwrap();
                    process.record_exit_status(7 << 8);
                    pane.mark_exit_status_ready();
                });

            // When
            assert!(pane_editor::finish_editor(core.server_borrow(), key).is_none());

            // Then
            assert!(!path.exists());
            assert!(
                callback
                    .borrow()
                    .is_none(),
                "failed completion is consumed once"
            );
            assert_editor_detached(&core, key);
            let buffers = core
                .format_borrow()
                .buffers();
            assert_eq!(
                buffers
                    .get(b"edited")
                    .unwrap()
                    .data(),
                b"original\n"
            );
        }

        /// Given a cancelled pane-owned editor, when its handle drops and the pane finishes, then only the owner unlinks.
        #[test]
        fn cancelled_editor_unlinks_only_when_the_pane_owned_state_drops() {
            use std::{fs, process};

            use soma_test_harness::child_test;

            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let root = child_test::repo_root().join("_ref/tmp");
            fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("editor-delivery-cancel-{}.txt", process::id()));
            fs::write(&path, b"cancelled").unwrap();
            let log = Rc::new(RefCell::new(Vec::<&'static str>::new()));
            let callback: Rc<RefCell<Option<EditorContinuation>>> =
                Rc::new(RefCell::new(Some(EditorContinuation::Discard)));
            let handle = SpawnEditorState::new(42, Rc::clone(&callback));
            let key = register_editor_pane(&core);
            install_editor(
                &core,
                key,
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                Some(42),
                Rc::clone(&callback),
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    let process = processes
                        .processes_mut()
                        .get_mut(key)
                        .unwrap();
                    process.record_exit_status(0);
                    pane.mark_exit_status_ready();
                });

            // When
            spawn_cancel_editor(Some(&handle));
            assert!(
                callback
                    .borrow()
                    .is_none(),
                "cancellation must remove delivery before completion"
            );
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
            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let callback: Rc<RefCell<Option<EditorContinuation>>> =
                Rc::new(RefCell::new(Some(EditorContinuation::Discard)));
            spawn_cancel_editor(Some(&SpawnEditorState::new(42, Rc::clone(&callback))));
            assert!(
                callback
                    .borrow()
                    .is_none(),
                "cancelled editor retained a delivery"
            );
            let key = register_editor_pane(&core);
            install_editor(&core, key, None, Some(42), callback);

            // When
            finish_editor(&core, key);
            finish_editor(&core, key);

            // Then
            core.mux_borrow()
                .with_registry(|registry| {
                    registry
                        .pane(key)
                        .unwrap();
                });
            assert!(
                !core
                    .server_borrow()
                    .state()
                    .pane_editors()
                    .is_pending(key)
            );
        }

        /// Given an editor-owned raw file, when a cancellation handle is dropped, then only the
        /// owning state removes the path and binary contents remain readable until that point.
        #[test]
        fn cancellation_handle_does_not_unlink_the_editors_file() {
            use std::{fs, process};

            use soma_test_harness::child_test;
            // Given
            let root = child_test::repo_root().join("_ref/tmp");
            fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("mux-editor-owner-{}.txt", process::id()));
            fs::write(&path, b"raw\0\xff\n").unwrap();
            let file = EditorFile::new(
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                Some(42),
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
            use std::{fs, process};

            use soma_mux::window;
            use soma_test_harness::child_test;

            use crate::test_fixtures;
            // Given
            let core = test_fixtures::test_core();
            let root = child_test::repo_root().join("_ref/tmp");
            fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("mux-editor-{}.txt", process::id()));
            let expected = b"edited\0raw-\xff\n";
            fs::write(&path, expected).unwrap();
            let key = register_editor_pane(&core);
            let callback = buffer_completion(&core);
            install_editor(
                &core,
                key,
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                Some(42),
                Rc::clone(&callback),
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    let process = processes
                        .processes_mut()
                        .get_mut(key)
                        .unwrap();
                    process.record_exit_status(0);
                    pane.mark_exit_status_ready();
                    assert!(
                        pane.flags()
                            .contains(window::flags::PaneFlags::STATUSREADY | window::flags::PaneFlags::EXITED),
                        "wait status did not commit both exit flags"
                    );
                });

            // When
            let delivery = pane_editor::finish_editor(core.server_borrow(), key).unwrap();
            assert!(
                callback
                    .borrow()
                    .is_none()
            );
            assert_editor_detached(&core, key);
            assert_eq!(delivery.bytes, expected, "completion bytes changed");
            editor::deliver_editor(core.command_borrow(), delivery);
            assert_editor_detached(&core, key);

            // Then
            let buffers = core
                .format_borrow()
                .buffers();
            assert_eq!(
                buffers
                    .get(b"edited")
                    .unwrap()
                    .data(),
                expected
            );
            assert!(!path.exists(), "editor temporary file survived completion");
        }

        /// Without a successful child status, completion is consumed without opening the nonexistent file.
        #[test]
        fn failed_editor_consumes_completion_without_delivery() {
            use crate::test_fixtures;

            let core = test_fixtures::test_core();
            let key = register_editor_pane(&core);
            let callback = buffer_completion(&core);
            install_editor(
                &core,
                key,
                Some(BString::from(b"/nonexistent/mux-editor")),
                Some(42),
                Rc::clone(&callback),
            );

            assert!(pane_editor::finish_editor(core.server_borrow(), key).is_none());

            assert!(
                callback
                    .borrow()
                    .is_none(),
                "failed editor did not consume completion"
            );
            assert_editor_detached(&core, key);
            let buffers = core
                .format_borrow()
                .buffers();
            assert_eq!(
                buffers
                    .get(b"edited")
                    .unwrap()
                    .data(),
                b"original\n"
            );
        }

        /// Dropping a pathless handle does not cancel successful delivery; both stores are detached first.
        #[test]
        fn dropping_handle_alone_keeps_delivery_and_file_ownership() {
            use std::{fs, process};

            use soma_test_harness::child_test;

            use crate::test_fixtures;
            let core = test_fixtures::test_core();
            let root = child_test::repo_root().join("_ref/tmp");
            let path = root.join(format!("editor-handle-delivery-{}.txt", process::id()));
            fs::write(&path, b"edited\0\xff").unwrap();
            let key = register_editor_pane(&core);
            let callback = buffer_completion(&core);
            let handle = SpawnEditorState::new(42, Rc::clone(&callback));
            install_editor(
                &core,
                key,
                Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                Some(42),
                callback,
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    let process = processes
                        .processes_mut()
                        .get_mut(key)
                        .unwrap();
                    process.record_exit_status(0);
                    pane.mark_exit_status_ready();
                });
            drop(handle);
            assert!(path.exists());
            let delivery = pane_editor::finish_editor(core.server_borrow(), key).unwrap();
            assert!(path.exists());
            assert_eq!(delivery.bytes, b"edited\0\xff");
            assert_editor_detached(&core, key);
            editor::deliver_editor(core.command_borrow(), delivery);
            assert_editor_detached(&core, key);
            let buffers = core
                .format_borrow()
                .buffers();
            assert_eq!(
                buffers
                    .get(b"edited")
                    .unwrap()
                    .data(),
                b"edited\0\xff"
            );
            assert!(!path.exists());
        }

        /// A successful exit with an unreadable replacement consumes completion without changing the buffer.
        #[test]
        fn unreadable_file_with_successful_status_releases_completion_once() {
            use crate::test_fixtures;
            let core = test_fixtures::test_core();
            let key = register_editor_pane(&core);
            let callback = buffer_completion(&core);
            install_editor(
                &core,
                key,
                Some(BString::from(b"/nonexistent/mux-editor")),
                Some(42),
                Rc::clone(&callback),
            );
            core.mux_borrow()
                .with_registry_and_pane_process_mut(|registry, processes| {
                    let pane = registry
                        .pane_mut(key)
                        .unwrap();
                    let process = processes
                        .processes_mut()
                        .get_mut(key)
                        .unwrap();
                    process.record_exit_status(0);
                    pane.mark_exit_status_ready();
                });
            assert!(pane_editor::finish_editor(core.server_borrow(), key).is_none());
            assert!(
                callback
                    .borrow()
                    .is_none()
            );
            assert_editor_detached(&core, key);
            let buffers = core
                .format_borrow()
                .buffers();
            assert_eq!(
                buffers
                    .get(b"edited")
                    .unwrap()
                    .data(),
                b"original\n"
            );
        }
    }

    mod environment_composition {
        use super::*;
        use crate::test_fixtures::IoFixture;
        use crate::test_fixtures::root::identify_environment;

        /// Given an unattached client's raw PATH, when spawn inherits it, then it overrides the request
        /// environment and preserves bytes. (Identify only stores `name=value` entries, so a client PATH is
        /// never a cleared entry.)
        #[test]
        fn unattached_client_path_overrides_request_environment() {
            use tokio::runtime;

            use crate::test_fixtures;
            use crate::test_fixtures::root::control;
            // Given
            let runtime = runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let owner = test_fixtures::test_core();
            let root = owner.shared_state();
            let core = root.as_ref();
            let mut driver = IoFixture::start(owner).unwrap();
            let client = control::queued_client(core);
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
            use crate::test_fixtures;
            use crate::test_fixtures::root::control;
            // Given
            let core = test_fixtures::test_core();
            let client = control::queued_client(&core);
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

    mod spawn_targets {
        use soma_command::target::find_state::FindState;
        use soma_id::resolved_target::ResolvedTarget;

        use super::*;
        use crate::test_fixtures::root;
        use crate::test_fixtures::root::clients as test_fixtures;

        /// Given registered targets, when preparing a spawn, then their keys survive the borrow and empty targets clear them.
        #[test]
        fn registry_targets_preserve_and_clear_spawn_keys() {
            use crate::test_fixtures as command_test_support;
            // Given
            let core = command_test_support::test_core();
            let mux = core.mux_borrow();
            let (window, pane, _) = root::split_window(&core, 81, 24);
            let session = test_fixtures::session(&core, b"split");
            let winlink = mux.with_registry_mut(|registry| {
                registry
                    .winlinks_mut()
                    .add_winlink(session, 0)
                    .unwrap()
            });
            let mut target = FindState::default();
            let mut spawn = SpawnContext::default();

            // When
            mux.with_registry(|registry| {
                target.import_target(ResolvedTarget {
                    session: Some(session),
                    winlink: Some(winlink),
                    window: Some(window),
                    pane: Some(pane),
                    ..ResolvedTarget::ZEROED
                });
                spawn.set_session(target.session_in(registry));
                spawn.set_winlink(target.winlink_in(registry));
                spawn.set_pane(target.pane_in(registry));
            });

            // Then
            assert_eq!(spawn.session_key(), Some(session), "spawn lost its session");
            assert_eq!(spawn.winlink_key(), Some(winlink), "spawn lost its winlink");
            assert_eq!(spawn.pane_key(), Some(pane), "spawn lost its placement pane");

            // When
            mux.with_registry(|registry| {
                spawn.set_session(FindState::EMPTY.session_in(registry));
                spawn.set_winlink(FindState::EMPTY.winlink_in(registry));
                spawn.set_pane(FindState::EMPTY.pane_in(registry));
            });

            // Then
            assert_eq!(spawn.session_key(), None, "empty target kept a session");
            assert_eq!(spawn.winlink_key(), None, "empty target kept a winlink");
            assert_eq!(spawn.pane_key(), None, "empty target kept a pane");
        }
    }
}
