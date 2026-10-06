#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::io::{self, Read, Write};
use std::mem;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::rc::Rc;
use std::sync::Weak;

use bstr::BString;
use nix::sys::signal::Signal;
use nix::unistd::{ForkResult, fork};
use rustix::process::{chdir, getcwd};
use rustix::pty::ptsname;
use rustix::termios::Winsize;
use smallvec::SmallVec;

use crate::app::core::CoreState;
use crate::app::driver::IoContext;
use crate::app::server_actions::ServerActions;
use crate::app::server_client::server_client_get_cwd;
use crate::command::arguments::{ArgValue, Args};
use crate::command::cmd::{CmdFlow, CmdResult, cmd_log_argv, cmd_stringify_words};
use crate::command::cmd_find::FindFlags;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_queue::QueueItemId;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::environment::Environment;
use crate::error::{Error, MuxError, Result, WinLinkIndexFormat};
use crate::format::FormatTree;
use crate::mux::layout::{layout_assign_pane, layout_close_pane, layout_floating_pane, layout_init};
use crate::mux::model::{ClientKey, LayoutNodeKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
pub use crate::mux::session::Session;
pub use crate::mux::window::LayoutGeometry;

pub use crate::mux::window::{Pane, WinLink};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::pane::{PaneSpawnData, pane_child_exec};
use crate::process::{_exit, ExecSignalState, PreparedArgv, PreparedEnvironment, PreparedShellArgv0, PwdMode};

use crate::events::{Events, Notification, NotificationData};
use crate::mux::resize::default_window_size;

use crate::mux::window::window_pane_resize;
use crate::ui::window_border::WindowBorder;

use crate::app::log::LogBytes;
use crate::app::tmux::checkshell;
use crate::platform::bytes::{build_c_string, c_string_bytes};
use crate::platform::pty::open_pty;
use crate::terminal::screen::ScreenMode;

type PendingEditorCallback = Box<dyn FnOnce(&CoreState, Vec<u8>)>;

pub struct SpawnEditorState {
    path: Option<BString>,
    pid: i32,
    callback: Rc<RefCell<Option<PendingEditorCallback>>>,
}

impl SpawnEditorState {
    /// Delivers a detached editor's result once; dropping this state cleans up its temporary file.
    pub(crate) fn finish(self, core: &CoreState, flags: crate::mux::window::PaneFlags, exit_status: i32) {
        let mut status = 128 + Signal::SIGHUP as i32;
        if flags.contains(crate::mux::window::PaneFlags::STATUSREADY) {
            if exit_status & 0x7f == 0 {
                status = (exit_status & 0xff00) >> 8;
            } else if ((exit_status & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
                status = (exit_status & 0x7f) + 128;
            }
        }
        let Some(callback) = self.take_callback() else {
            return;
        };
        if status != 0 {
            callback(core, Vec::new());
            return;
        }
        // As before, an unreadable or empty editor file delivers an empty replacement.
        let buffer = self
            .read_buffer()
            .unwrap_or_default();
        callback(core, buffer);
    }

    /// The editor pane's process; handles are only given out once it has spawned.
    pub(crate) fn pid(&self) -> i32 {
        self.pid
    }

    fn cancellation_handle(&self) -> Box<Self> {
        Box::new(Self {
            path: None,
            pid: self.pid,
            callback: Rc::clone(&self.callback),
        })
    }

    fn take_callback(&self) -> Option<PendingEditorCallback> {
        self.callback
            .borrow_mut()
            .take()
    }

    fn read_buffer(&self) -> io::Result<Vec<u8>> {
        let path = self
            .path
            .as_ref()
            .expect("the pane owns the editor path");
        let path = std::ffi::OsStr::from_bytes(c_string_bytes(path));
        let file = std::fs::File::open(path)?;
        let length = file
            .metadata()?
            .len() as usize;
        let mut buffer = Vec::with_capacity(length);
        // Read the sampled size exactly: a truncated file discards the whole replacement, as before.
        file.take(length as u64)
            .read_to_end(&mut buffer)?;
        if buffer.len() != length {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(buffer)
    }
}

impl Drop for SpawnEditorState {
    fn drop(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        let path = std::ffi::OsStr::from_bytes(c_string_bytes(path));
        // Cleanup remains best-effort, including when the editor already removed its temporary file.
        let _ = std::fs::remove_file(path);
    }
}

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
    pub(crate) fn new(session: Option<&Session>) -> Self {
        let mut context = Self::default();
        context.set_session(session);
        context
    }

    pub(crate) fn set_layout_cell(&mut self, cell: Option<LayoutNodeKey>) {
        self.layout_cell = cell;
    }

    pub(crate) fn set_name(&mut self, name: Option<BString>) {
        self.name = name;
    }

    pub(crate) fn set_index(&mut self, index: Option<i32>) {
        self.index = index;
    }

    pub(crate) fn set_cwd(&mut self, cwd: Option<BString>) {
        self.cwd = cwd;
    }

    pub(crate) fn set_flags(&mut self, flags: SpawnFlags) {
        self.flags = flags;
    }

    pub(crate) fn insert_flags(&mut self, flags: SpawnFlags) {
        self.flags
            .insert(flags);
    }

    /// Applies repeated environment flags in command order, including unset entries.
    pub(crate) fn add_environment(&mut self, arguments: &Args) {
        for value in arguments.flag_values(b'e') {
            self.environment
                .put(
                    value
                        .string()
                        .expect("environment flag values are strings"),
                    false,
                );
        }
    }

    pub(crate) fn set_arguments(&mut self, arguments: &Args) {
        self.argv
            .clear();
        self.argv
            .reserve(
                arguments
                    .values()
                    .len(),
            );
        for (index, argument) in arguments
            .values()
            .iter()
            .enumerate()
        {
            if matches!(argument, ArgValue::None) {
                continue;
            }
            let text = arguments
                .string(index)
                .expect("argument index came from the same collection");
            self.argv
                .push(BString::from(text));
        }
    }

    /// Records the spawning session.
    pub fn set_session(&mut self, session: Option<&Session>) {
        self.session = session.and_then(Session::key);
    }

    /// Records the spawning winlink.
    pub fn set_winlink(&mut self, winlink: Option<&WinLink>) {
        self.winlink = winlink.and_then(WinLink::key);
    }

    /// Records the pane used for respawn or placement.
    pub fn set_pane(&mut self, pane: Option<&Pane>) {
        self.pane = pane.and_then(Pane::key);
    }

    pub(crate) fn session_key(&self) -> Option<SessionKey> {
        self.session
    }

    pub(crate) fn winlink_key(&self) -> Option<WinLinkKey> {
        self.winlink
    }

    pub(crate) fn pane_key(&self) -> Option<PaneKey> {
        self.pane
    }

    fn apply_command(&mut self, pane: &mut Pane, default_command: Option<BString>, cwd: Option<BString>) {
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
}
use crate::platform::{PATH_BSHELL, PATH_DEFPATH, PATH_TMP};

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(crate) struct SpawnFlags: u32 {
        const KILL = 0x1;
        const DETACHED = 0x2;
        const RESPAWN = 0x4;
        const BEFORE = 0x8;
        const NONOTIFY = 0x10;
        const FULLSIZE = 0x20;
        const EMPTY = 0x40;
        const ZOOM = 0x80;
        const FLOATING = 0x100;
        const HORIZONTAL = 0x200;
        const SPLIT = 0x400;
        const MODAL = 0x800;
        const FLOATOVERZOOM = 0x1000;
    }
}

fn make_absolute_cwd(cwd: BString, base: &[u8]) -> BString {
    let mut absolute = Vec::with_capacity(base.len() + usize::from(!cwd.is_empty()) + cwd.len());
    absolute.extend_from_slice(base);
    if !cwd.is_empty() {
        absolute.push(b'/');
    }
    absolute.extend_from_slice(&cwd);
    BString::from(absolute)
}

struct SpawnCommand {
    shell: CString,
    cwd: CString,
    argv: Vec<CString>,
}

impl SpawnCommand {
    fn new(shell: &[u8], cwd: &[u8], arguments: &[BString]) -> Self {
        let mut argv = Vec::with_capacity(arguments.len());
        for argument in arguments {
            argv.push(build_c_string(|output| output.bytes(argument)));
        }
        Self {
            shell: build_c_string(|output| output.bytes(shell)),
            cwd: build_c_string(|output| output.bytes(cwd)),
            argv,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RespawnTarget {
    Pane,
    Window,
}

struct RespawnModelPins {
    core: Weak<CoreState>,
    session: SessionKey,
    window: WindowKey,
}

impl Drop for RespawnModelPins {
    fn drop(&mut self) {
        let Some(core) = self
            .core
            .upgrade()
        else {
            return;
        };
        if core.with_registry(|registry| {
            registry
                .window(self.window)
                .is_some()
        }) {
            core.windows()
                .release_window(self.window, b"respawn request");
        }
        if core.with_registry(|registry| {
            registry
                .session(self.session)
                .is_some()
        }) {
            core.sessions()
                .unpin(self.session, b"respawn request");
        }
    }
}

pub(crate) struct OwnedRespawnRequest {
    item: QueueItemId,
    _pins: RespawnModelPins,
    session: SessionKey,
    window: WindowKey,
    pane: Option<PaneKey>,
    window_index: i32,
    argv: Vec<BString>,
    environment: Environment,
    cwd: Option<BString>,
    flags: SpawnFlags,
}

fn respawn_snapshot_cwd(core: &CoreState, item: QueueItemId, requested_cwd: Option<&[u8]>) -> Option<BString> {
    let requested_cwd = requested_cwd?;

    let client = core
        .command_queues()
        .item(item)
        .client_key();
    let target_session = core
        .command_queues()
        .item(item)
        .target()
        .session_key();
    let mut tree = crate::format::FormatTree::new_with_defaults(core, item, client, target_session, None, None);
    let cwd = tree.expand(requested_cwd);
    if cwd.starts_with(b"/") {
        return Some(cwd);
    }
    let base = server_client_get_cwd(core, client, target_session);
    Some(make_absolute_cwd(cwd, &base))
}

impl Environment {
    fn inherit_spawn_path(&mut self, core: &CoreState, client_key: Option<ClientKey>) {
        let Some(client_key) = client_key else {
            return;
        };
        let path = core.with_registry(|registry| {
            let client = registry.client(client_key)?;
            if registry
                .client_session(client_key)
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
        self.set(b"PATH", value, false);
    }
}

pub(crate) fn prepare_respawn_request(
    core: &CoreState,
    item: QueueItemId,
    mut context: SpawnContext,
    target: RespawnTarget,
) -> Result<OwnedRespawnRequest> {
    // Preparing the request pins the session and window; the link itself is only read.
    let session_key = context
        .session_key()
        .expect("respawn session is registered");
    let winlink_key = context
        .winlink_key()
        .expect("respawn winlink is registered");
    let flags = context.flags;
    let (window_key, window_index, has_running_pane) = core.with_registry(|registry| {
        let winlink = registry
            .winlink(winlink_key)
            .expect("respawn winlink is live");
        let window_key = winlink
            .window_key()
            .expect("respawn winlink has a window");
        let window = registry
            .window(window_key)
            .expect("respawn window is live");
        let has_running_pane = matches!(target, RespawnTarget::Window)
            && !flags.contains(SpawnFlags::KILL)
            && window.has_running_pane(registry);
        (window_key, winlink.index(), has_running_pane)
    });
    let session_name = core.with_registry(|registry| {
        registry
            .session(session_key)
            .expect("respawn session is live")
            .name()
            .to_owned()
    });
    let pane = match target {
        RespawnTarget::Pane => {
            let pane_key = context
                .pane_key()
                .expect("respawn pane is registered");
            let has_descriptor = core.with_registry(|registry| {
                registry
                    .pane(pane_key)
                    .expect("respawn pane is live")
                    .descriptor()
                    .is_some()
            });
            if has_descriptor && !flags.contains(SpawnFlags::KILL) {
                let base = option_number(core, OptionOwner::Window(window_key), b"pane-base-index") as u32;
                let pane_index = core
                    .with_registry(|registry| {
                        registry
                            .window(window_key)
                            .expect("respawn window is live")
                            .pane_index(pane_key, base)
                    })
                    .unwrap_or(0);
                return Err(MuxError::PaneActive {
                    session: session_name,
                    window_index,
                    pane_index,
                }
                .into());
            }
            Some(
                context
                    .pane_key()
                    .expect("respawn pane is registered"),
            )
        }
        RespawnTarget::Window => {
            if !flags.contains(SpawnFlags::KILL) && has_running_pane {
                return Err(MuxError::WindowActive {
                    session: session_name,
                    index: window_index,
                }
                .into());
            }
            None
        }
    };

    let requested_cwd = context
        .cwd
        .as_ref()
        .map(|cwd| cwd.as_slice());
    let cwd = respawn_snapshot_cwd(core, item, requested_cwd);
    context
        .environment
        .inherit_spawn_path(
            core,
            core.command_queues()
                .item(item)
                .client_key(),
        );
    core.sessions()
        .pin(session_key, b"respawn request");
    core.windows()
        .retain_window(window_key, b"respawn request");

    let request = OwnedRespawnRequest {
        item,
        _pins: RespawnModelPins {
            core: core.cleanup_token(),
            session: session_key,
            window: window_key,
        },
        session: session_key,
        window: window_key,
        pane,
        window_index,
        argv: context.argv,
        environment: context.environment,
        cwd,
        flags,
    };
    Ok(request)
}

impl OwnedRespawnRequest {
    fn target_winlink(&self, core: &CoreState) -> Option<WinLinkKey> {
        core.with_registry(|registry| {
            let session = registry.session(self.session)?;
            registry.window(self.window)?;
            if let Some(pane) = self.pane {
                registry.pane(pane)?;
            }
            let key = session
                .windows()
                .get(&self.window_index)
                .copied()?;
            let winlink = registry.winlink(key)?;
            (winlink.window_key() == Some(self.window)).then_some(key)
        })
    }
}

fn run_respawn_request(core: &CoreState, request: &mut OwnedRespawnRequest) -> CmdResult {
    let result = if let Some(winlink) = request.target_winlink(core) {
        let mut context = SpawnContext {
            session: Some(request.session),
            winlink: Some(winlink),
            pane: request.pane,
            argv: mem::take(&mut request.argv),
            environment: mem::take(&mut request.environment),
            cwd: request
                .cwd
                .take(),
            flags: request.flags,
            ..Default::default()
        };
        if request
            .pane
            .is_some()
        {
            spawn_pane(core, &mut context, Some(request.item), None).map(|pane_key| {
                let window = core.with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(pane_key)
                        .expect("respawn pane is live");
                    pane.insert_flags(crate::mux::window::PaneFlags::REDRAW);
                    pane.window_key()
                        .expect("respawn pane window key")
                });
                crate::app::server_actions::ServerActions::new(core).redraw_window_borders(window);
                crate::app::server_actions::ServerActions::new(core).status_window(window);
            })
        } else {
            spawn_window(core, &mut context, Some(request.item), None).map(|winlink_key| {
                let window = core.with_registry(|registry| {
                    registry
                        .winlink(winlink_key)
                        .expect("respawn link is live")
                        .window_key()
                        .expect("respawn window key")
                });
                crate::app::server_actions::ServerActions::new(core).redraw_window(window);
            })
        }
    } else {
        Err(MuxError::SpawnTargetGone.into())
    };
    if let Err(cause) = result {
        let error = Error::from(
            if request
                .pane
                .is_some()
            {
                MuxError::PaneRespawn {
                    cause: Box::new(cause),
                }
            } else {
                MuxError::WindowRespawn {
                    cause: Box::new(cause),
                }
            },
        );
        core.command_queues()
            .item(request.item)
            .report(&error);
        return Err(error);
    }
    Ok(CmdFlow::Normal)
}

pub(crate) fn commit_respawn_request_now(core: &CoreState, mut request: OwnedRespawnRequest) -> CmdResult {
    if !core
        .command_queues()
        .item(request.item)
        .is_current()
    {
        return Ok(CmdFlow::Normal);
    }
    let retval = run_respawn_request(core, &mut request);
    drop(request);
    retval
}

pub(crate) fn commit_respawn_request(mut request: OwnedRespawnRequest, io: &mut IoContext<'_>) -> bool {
    let item = request.item;
    if !io
        .core()
        .command_queues()
        .item(item)
        .is_current()
    {
        return false;
    }
    let retval = run_respawn_request(io.core(), &mut request);
    drop(request);
    io.core()
        .command_queues()
        .complete_pending(item, retval, io)
}

pub(crate) fn cancel_respawn_request(request: OwnedRespawnRequest, io: &mut IoContext<'_>) -> bool {
    let item = request.item;
    if !io
        .core()
        .command_queues()
        .item(item)
        .is_current()
    {
        return false;
    }
    let respawning_pane = request
        .pane
        .is_some();
    let cause = Box::new(MuxError::SpawnTargetGone.into());
    let error = Error::from(if respawning_pane {
        MuxError::PaneRespawn {
            cause,
        }
    } else {
        MuxError::WindowRespawn {
            cause,
        }
    });
    io.core()
        .command_queues()
        .item(item)
        .report(&error);
    drop(request);
    io.core()
        .command_queues()
        .complete_pending(item, Err(error), io)
}

impl SpawnContext {
    /// Logs the request identity before creation or respawn changes its targets.
    fn log(&self, core: &CoreState, from: &str) {
        let name: &[u8] = match &self.name {
            Some(name) => name,
            None => b"none",
        };
        crate::log_debug!("{from}: name={}, flags={:#x}", LogBytes::new(name), self.flags);

        let (session_id, window_index, pane_id) = core.with_registry(|registry| {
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
    fn fire_pane_created(&self, core: &CoreState, pane_key: PaneKey) {
        let mut target = FindState::default();
        let winlink_key = self
            .winlink_key()
            .expect("spawn link must be registered");
        target.fill_from_winlink_pane(core, winlink_key, pane_key, FindFlags::empty());
        let mut payload = NotificationData::new();
        payload.set_target_keys(core, &target);
        payload.set_session_key(
            core,
            b"session",
            self.session_key()
                .expect("spawn session must be registered"),
        );
        let (window, index) = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("created pane must be live");
            let winlink = registry
                .winlink(winlink_key)
                .expect("spawn link must be live");
            let command = cmd_stringify_words(
                core.utf8(),
                pane.argv()
                    .iter()
                    .map(|argument| argument.as_slice()),
            );
            if !command.is_empty() {
                payload.set(b"pane_command", &command);
            } else if let Some(shell) = pane.shell() {
                payload.set(b"pane_command", shell);
            }
            if let Some(cwd) = pane.cwd() {
                payload.set(b"pane_current_path", cwd);
            }
            (
                pane.window_key()
                    .expect("created pane must have a window"),
                winlink.index(),
            )
        });
        payload.set_window_key(core, b"window", window);
        payload.set_int(b"window_index", index);
        payload.set_pane_key(core, b"pane", pane_key);
        payload.set_int(
            b"created_empty",
            i32::from(
                self.flags
                    .contains(SpawnFlags::EMPTY),
            ),
        );
        payload.set_int(
            b"created_respawn",
            i32::from(
                self.flags
                    .contains(SpawnFlags::RESPAWN),
            ),
        );
        Events::new(core).fire(Notification::PaneCreated(payload));
    }
}
/// Creates or respawns a window; model borrows end before layout, process and notification effects.
pub(crate) fn spawn_window(
    core: &CoreState,
    context: &mut SpawnContext,
    item: Option<QueueItemId>,
    client: Option<ClientKey>,
) -> Result<WinLinkKey> {
    let session_key = context
        .session_key()
        .expect("spawn session is registered");
    let session_owner = OptionOwner::Session(session_key);
    let mut flags = context.flags;
    let is_respawn = flags.contains(SpawnFlags::RESPAWN);
    context.log(core, "spawn_window");

    // Respawn retains the first pane, with layout teardown committed before pane destruction.
    let (winlink_key, window_key) = if is_respawn {
        let winlink_key = context
            .winlink_key()
            .expect("respawn link is registered");
        let (window_key, retained_key) = core.with_registry(|registry| -> Result<_> {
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
            let error = if !flags.contains(SpawnFlags::KILL) && window.has_running_pane(registry) {
                Some(MuxError::WindowActive {
                    session: session
                        .name()
                        .to_owned(),
                    index: winlink.index(),
                })
            } else if window
                .pane_keys()
                .any(|key| {
                    let pane = registry
                        .pane(key)
                        .expect("window pane is registered");
                    pane.endpoint()
                        .is_some()
                        || pane
                            .pipe_endpoint()
                            .is_some()
                })
            {
                Some(MuxError::WindowClosePending {
                    session: session
                        .name()
                        .to_owned(),
                    index: winlink.index(),
                })
            } else {
                None
            };
            if let Some(error) = error {
                return Err(error.into());
            }
            Ok((
                window_key,
                window
                    .pane_keys()
                    .next()
                    .expect("respawn window has a pane"),
            ))
        })?;
        context.pane = Some(retained_key);
        let detached_panes = core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("respawn window is live");
            window.take_first_pane();
            window.remove_layout(false)
        });
        crate::mux::layout::LayoutTree::clear_pane_cells(core, &detached_panes);
        core.windows()
            .destroy_panes(window_key);
        let size = core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("respawn window is live");
            window.restore_first_pane(retained_key);
            window.size()
        });
        window_pane_resize(core, retained_key, size);
        layout_init(core, window_key, retained_key);
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("respawn window is live")
                .set_active(None)
        });
        core.windows()
            .set_active_pane(window_key, retained_key, false);
        (winlink_key, window_key)
    } else {
        if let Some(index) = context.index {
            let old_link = core.with_registry(|registry| {
                registry
                    .session(session_key)
                    .expect("spawn session is live")
                    .winlink_at_index(index)
            });
            if let Some(link) = old_link {
                if !flags.contains(SpawnFlags::KILL) {
                    return Err(MuxError::WinLinkIndexInUse {
                        index,
                        format: WinLinkIndexFormat::Sentence,
                    }
                    .into());
                }
                core.with_registry_mut(|registry| {
                    registry
                        .winlink_mut(link)
                        .expect("unlinked winlink is live")
                        .clear_alerts();
                });
                Events::new(core)
                    .fire(Notification::WindowUnlinked(NotificationData::for_winlink_key(core, link)));
                core.with_registry_mut(|registry| {
                    registry
                        .winlinks_mut()
                        .remove_history(session_key, link)
                });
                core.windows()
                    .remove_link(link, None);
                let was_current = core.with_registry_mut(|registry| {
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
                    flags.remove(SpawnFlags::DETACHED);
                }
            }
        }
        // The registry still encodes next-free searches as -1 minus the base index.
        let index = match context.index {
            Some(index) => index,
            None => (-1 - option_number(core, session_owner, b"base-index")) as i32,
        };
        context.winlink = core.with_registry_mut(|registry| {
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
        let size = default_window_size(core, client, session_key, None, None);
        let window_key = core
            .windows()
            .create_window(size.width, size.height, size.xpixel, size.ypixel);
        core.with_registry_mut(|registry| {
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
        core.windows()
            .set_link_window(winlink_key, window_key);
        (winlink_key, window_key)
    };

    context
        .flags
        .insert(SpawnFlags::NONOTIFY);
    if let Err(cause) = spawn_pane(core, context, item, client) {
        if !is_respawn {
            core.windows()
                .remove_link(winlink_key, None);
        }
        return Err(cause);
    }
    if !is_respawn {
        if let Some(name) = &context.name {
            core.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window_key)
                    .expect("spawned window is live");
                let _ = window.rename(name.clone());
                window
                    .options_mut()
                    .set_number(b"automatic-rename", 0);
            });
        } else {
            let name = core
                .windows()
                .default_name(window_key);
            let _ = core.with_registry_mut(|registry| {
                registry
                    .window_mut(window_key)
                    .expect("spawned window is live")
                    .rename(name)
            });
        }
        WindowBorder::new(core).set_fill_cells(window_key);
    }
    if !flags.contains(SpawnFlags::DETACHED) {
        let window_index = core.with_registry(|registry| {
            registry
                .winlink(winlink_key)
                .expect("spawned link is live")
                .index()
        });
        core.sessions()
            .select(session_key, window_index);
    }
    if !is_respawn {
        Events::new(core).fire(Notification::WindowCreated(NotificationData::for_window(core, window_key)));
        Events::new(core).fire(Notification::WindowLinked(NotificationData::for_winlink_key(core, winlink_key)));
    }
    core.session_groups()
        .synchronize_from(session_key);
    Ok(winlink_key)
}

/// Creates or respawns a pane, returning its identity only after process and layout setup completes.
pub(crate) fn spawn_pane(
    core: &CoreState,
    context: &mut SpawnContext,
    item: Option<QueueItemId>,
    client: Option<ClientKey>,
) -> Result<PaneKey> {
    let flags = context.flags;
    let session_key = context
        .session_key()
        .expect("spawn session is registered");
    let winlink_key = context
        .winlink_key()
        .expect("spawn link is registered");
    let (window_key, window_index, has_modal) = core.with_registry(|registry| {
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
    let session_owner = OptionOwner::Session(session_key);
    let (target_session, client_key) = if let Some(item) = item {
        let queue_item = core
            .command_queues()
            .item(item);
        (
            queue_item
                .target()
                .session_key(),
            queue_item.client_key(),
        )
    } else {
        (Some(session_key), client)
    };
    context.log(core, "spawn_pane");
    if flags.contains(SpawnFlags::MODAL) {
        if !flags.contains(SpawnFlags::FLOATING) {
            return Err(MuxError::PaneModalNotFloating.into());
        }
        if has_modal {
            return Err(MuxError::WindowModalOccupied.into());
        }
    }
    let cwd = if let Some(cwd_format) = context
        .cwd
        .as_ref()
    {
        let requested_cwd = if item.is_some() {
            FormatTree::expand_single(core, item, cwd_format, client_key, target_session, None, None)
        } else {
            cwd_format.clone()
        };
        if requested_cwd.starts_with(b"/") {
            Some(requested_cwd)
        } else {
            let base = server_client_get_cwd(core, client_key, target_session);
            Some(make_absolute_cwd(requested_cwd, &base))
        }
    } else if !flags.contains(SpawnFlags::RESPAWN) {
        Some(server_client_get_cwd(core, client_key, target_session))
    } else {
        None
    };
    let history_limit = option_number(core, session_owner, b"history-limit") as u32;
    let pane_key = if flags.contains(SpawnFlags::RESPAWN) {
        let pane_key = context
            .pane_key()
            .expect("respawn pane is registered");
        let (has_descriptor, close_pending) = core.with_registry(|registry| {
            let pane = registry
                .pane(pane_key)
                .expect("respawn pane is live");
            (
                pane.descriptor()
                    .is_some(),
                pane.endpoint()
                    .is_some()
                    || pane
                        .pipe_endpoint()
                        .is_some(),
            )
        });
        if has_descriptor && !flags.contains(SpawnFlags::KILL) {
            let base = option_number(core, OptionOwner::Window(window_key), b"pane-base-index") as u32;
            let pane_index = core
                .with_registry(|registry| {
                    registry
                        .window(window_key)
                        .expect("spawn window is live")
                        .pane_index(pane_key, base)
                })
                .unwrap_or(0);
            return Err(core.with_registry(|registry| {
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
            return Err(core.with_registry(|registry| {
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
        core.modes()
            .reset_all(pane_key);
        let input = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("respawn pane is live");
            pane.base_mut()
                .reinit(core, false);
            let input = pane.take_input_parser();
            pane.reset_output_offsets();
            input
        });
        drop(input);
        let clients = core.with_registry(|registry| {
            let mut clients = SmallVec::<[_; 4]>::new();
            for key in registry.client_keys() {
                let client = registry
                    .client(key)
                    .expect("active client is registered");
                if client
                    .flags()
                    .contains(crate::app::server_client::ClientFlags::CONTROL)
                {
                    clients.push(key);
                }
            }
            clients
        });
        for client in clients {
            core.control_clients()
                .context(client)
                .reset_pane(pane_key);
        }
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("respawn pane is live")
                .remove_flags(
                    crate::mux::window::PaneFlags::STATUSREADY | crate::mux::window::PaneFlags::STATUSDRAWN,
                );
        });
        pane_key
    } else {
        let other = if context
            .layout_cell
            .is_some()
        {
            context.pane_key()
        } else {
            None
        };
        let pane_key = core
            .panes()
            .add(window_key, other, history_limit, context.flags);
        if let Some(layout_cell) = context.layout_cell {
            layout_assign_pane(core, window_key, layout_cell, pane_key, flags.contains(SpawnFlags::ZOOM));
        } else {
            layout_init(core, window_key, pane_key);
        }
        core.with_registry_mut(|registry| {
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
    };
    let default_command = if context
        .argv
        .is_empty()
        && !flags.contains(SpawnFlags::RESPAWN)
    {
        Some(option_string(core, session_owner, b"default-command"))
    } else {
        None
    };
    let pane_id = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane_key)
            .expect("spawn pane is live");
        context.apply_command(pane, default_command, cwd);
        pane.id()
            .get()
    });
    let mut child = Environment::for_session(core, Some(session_key), true);
    child.copy_from(&context.environment);
    child.set(b"TMUX_PANE", format!("%{pane_id}"), false);
    child.inherit_spawn_path(core, client_key);
    if child
        .find(b"PATH")
        .is_none()
    {
        child.set(b"PATH", PATH_DEFPATH.to_bytes(), false);
    }
    if !flags.contains(SpawnFlags::RESPAWN) {
        let mut shell = option_string(core, session_owner, b"default-shell");
        if !checkshell(&shell) {
            shell = BString::from(PATH_BSHELL.to_bytes());
        }
        let shell_length = c_string_bytes(&shell).len();
        shell.truncate(shell_length);
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("spawn pane is live")
                .set_shell(shell)
        });
    }
    let command = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("spawn pane is live");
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
                    core.utf8(),
                    pane.argv()
                        .iter()
                        .map(|argument| argument.as_slice())
                ))
            );
        }
        command
    });
    crate::log_debug!(
        "spawn_pane: cwd={}",
        LogBytes::new(
            command
                .cwd
                .to_bytes()
        )
    );
    let pane_argv: SmallVec<[&CStr; 4]> = command
        .argv
        .iter()
        .map(|argument| argument.as_c_str())
        .collect();
    cmd_log_argv(&pane_argv, c"spawn_pane");
    child.log_variables("spawn_pane: environment ");

    // No model borrow crosses fork. The parser is installed only after the signal mask is restored.
    let descriptor = start_pane_process(core, session_key, window_key, pane_key, &command, &child, flags)?;
    core.with_registry_mut(|registry| {
        registry
            .pane_mut(pane_key)
            .expect("spawn pane is live")
            .set_event(core, descriptor)
    });
    context.fire_pane_created(core, pane_key);
    if flags.contains(SpawnFlags::RESPAWN) {
        return Ok(pane_key);
    }
    if flags.contains(SpawnFlags::MODAL) {
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("spawn window is live")
                .begin_modal(pane_key)
        });
        core.windows()
            .redraw_active_switch(window_key, pane_key);
        core.windows()
            .set_active_pane(window_key, pane_key, !flags.contains(SpawnFlags::NONOTIFY));
    } else {
        let should_select = core.with_registry(|registry| {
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
            core.windows()
                .set_active_pane(window_key, pane_key, !flags.contains(SpawnFlags::NONOTIFY));
        }
    }
    if !flags.contains(SpawnFlags::NONOTIFY) {
        Events::new(core)
            .fire(Notification::WindowLayoutChanged(NotificationData::for_window(core, window_key)));
    }
    Ok(pane_key)
}

// Keeps the fork/exec boundary and its owned C buffers out of the model/layout flow.
fn start_pane_process(
    core: &CoreState,
    session_key: SessionKey,
    window_key: WindowKey,
    pane_key: PaneKey,
    command: &SpawnCommand,
    child: &Environment,
    flags: SpawnFlags,
) -> Result<Option<OwnedFd>> {
    let (size, session_termios, pane_id) = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("spawn pane is live");
        let window = registry
            .window(window_key)
            .expect("spawn window is live");
        let session = registry
            .session(session_key)
            .expect("spawn session is live");
        let grid = pane
            .base()
            .grid();
        let columns = grid.width() as u16;
        let rows = grid.height() as u16;
        let pixels = window.pixels();
        let size = Winsize {
            ws_col: columns,
            ws_row: rows,
            // A large cell-pixel size times the terminal dimension can exceed winsize's 16-bit fields.
            ws_xpixel: (pixels.width as u16).wrapping_mul(columns),
            ws_ypixel: (pixels.height as u16).wrapping_mul(rows),
        };
        (
            size,
            session
                .tio()
                .cloned(),
            pane.id(),
        )
    });
    let shell = command
        .shell
        .as_c_str();
    let cwd = command
        .cwd
        .as_c_str();
    let pane_argv: SmallVec<[&CStr; 4]> = command
        .argv
        .iter()
        .map(|argument| argument.as_c_str())
        .collect();
    // C buffers and prepared exec views are owned until fork completes. The child immediately
    // enters the allocation-free trampoline; only the parent accesses the registry or wraps the PTY fd.
    let signal_state = ExecSignalState::block_all();
    let mut descriptor = None;
    if flags.contains(SpawnFlags::EMPTY) {
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("spawn pane is live");
            pane.insert_flags(crate::mux::window::PaneFlags::EMPTY);
            pane.base_mut()
                .remove_mode(ScreenMode::CURSOR);
            pane.base_mut()
                .insert_mode(ScreenMode::CRLF);
        });
    } else {
        core.with_registry_mut(|registry| {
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
        let prepared_argv = if let Some(argv0) = &prepared_argv0 {
            let argv0 = argv0.as_c_str();
            match pane_argv.first() {
                None => PreparedArgv::from_words(&[argv0]),
                Some(command) => PreparedArgv::from_words(&[argv0, c"-c", command]),
            }
        } else {
            PreparedArgv::from_words(&pane_argv)
        };
        let argv_view = prepared_argv.child_view();
        let key = core
            .options(crate::config::options::OptionOwner::Global)
            .number(b"backspace") as u64;
        let backspace = key.min(0x7f) as u8;
        let home = core
            .home()
            .map(|home| build_c_string(|value| value.bytes(&home)));
        // Retain the old fixed getcwd buffer's limit even when the OS wrapper can return a longer path.
        let saved_cwd = getcwd(Vec::new())
            .ok()
            .filter(|path| {
                path.to_bytes()
                    .len()
                    < 4096
            });
        let mut actual_cwd = None;
        if saved_cwd.is_some() {
            if chdir(cwd).is_ok() {
                actual_cwd = Some(cwd);
            } else if home
                .as_deref()
                .is_some_and(|home| chdir(home).is_ok())
            {
                actual_cwd = home.as_deref();
            } else if chdir(c"/").is_ok() {
                actual_cwd = Some(c"/");
            }
        }
        let pwd = match actual_cwd {
            None => PwdMode::Preserve,
            Some(cwd) => PwdMode::Set(cwd),
        };
        let prepared_environment_variant = prepared_environment.variant(pwd);
        let environment_view = prepared_environment_variant.child_view();
        let exec_program = if pane_argv.len() <= 1 { shell } else { pane_argv[0] };
        let prepared_path = PreparedExec::prepare_path_for(exec_program, environment_view);
        let prepared_exec = PreparedExec::prepare(argv_view, environment_view, &prepared_path, PATH_BSHELL);
        let pane_spawn_data = PaneSpawnData {
            exec: ChildExec::borrowed(&prepared_exec),
            session_termios: session_termios.as_ref(),
            backspace,
            signal_state,
        };
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::spawn__start!(|| crate::runtime::trace::SPAWN_PANE);
        // As with forkpty's null termios argument, only the saved control codes are inherited in the child.
        let forked = open_pty(None, Some(size))
            .map_err(io::Error::from)
            .and_then(|pty| {
                // SAFETY: signals are blocked and every child input is prepared above. The child only
                // installs its PTY and enters the allocation-free trampoline, which execs or `_exit`s.
                match unsafe { fork() }.map_err(io::Error::from)? {
                    // SAFETY: the child reads its COW copy of the parent's prepared storage.
                    ForkResult::Child => unsafe {
                        if pty
                            .login()
                            .is_err()
                        {
                            _exit(1);
                        }
                        pane_child_exec(&pane_spawn_data)
                    },
                    ForkResult::Parent {
                        child,
                    } => {
                        drop(pty.slave);
                        Ok((child.as_raw(), pty.master))
                    }
                }
            });
        let (pid, master) = match forked {
            Ok(spawned) => spawned,
            Err(error) => {
                core.with_registry_mut(|registry| {
                    registry
                        .pane_mut(pane_key)
                        .expect("spawn pane is live")
                        .set_pid(-1);
                });
                #[cfg(feature = "usdt-probes")]
                crate::runtime::trace::probes::spawn__parent!(|| (
                    crate::runtime::trace::SPAWN_PANE,
                    -1,
                    error
                        .raw_os_error()
                        .unwrap_or(0),
                ));
                let error = Error::from(MuxError::SpawnFork {
                    source: error,
                });
                if !flags.contains(SpawnFlags::RESPAWN) {
                    ServerActions::new(core).remove_pane(pane_id);
                    layout_close_pane(core, pane_key);
                    core.windows()
                        .remove_pane(window_key, pane_key);
                }
                signal_state.restore_mask();
                return Err(error);
            }
        };
        let tty_name =
            ptsname(&master, Vec::new()).unwrap_or_else(|error| crate::fatal!(error, "ptsname failed"));
        let tty = BString::from(tty_name.into_bytes());
        descriptor = Some(master);
        core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("spawn pane is live");
            pane.set_pid(pid);
            pane.set_tty(tty);
        });
        #[cfg(feature = "usdt-probes")]
        crate::runtime::trace::probes::spawn__parent!(|| (crate::runtime::trace::SPAWN_PANE, pid, 0,));
        if let Some(saved_cwd) = saved_cwd
            && actual_cwd.is_some()
            && chdir(saved_cwd.as_c_str()).is_err()
            && home
                .as_deref()
                .is_none_or(|home| chdir(home).is_err())
        {
            let _ = chdir(c"/");
        }
    }
    core.with_registry_mut(|registry| {
        registry
            .pane_mut(pane_key)
            .expect("spawn pane is live")
            .remove_flags(crate::mux::window::PaneFlags::EXITED);
    });
    signal_state.restore_mask();
    Ok(descriptor)
}

pub fn spawn_cancel_editor(editor: Option<&SpawnEditorState>) {
    if let Some(editor) = editor {
        drop(editor.take_callback());
    }
}
/// Opens the client's editor in a modal pane, with temporary-file cleanup owned by the pane state.
pub(crate) fn spawn_editor(
    core: &CoreState,
    client_key: ClientKey,
    buffer: &[u8],
    callback: PendingEditorCallback,
) -> Option<Box<SpawnEditorState>> {
    let (session_key, winlink_key, window_key, geometry) = core.with_registry(|registry| {
        let session = registry
            .client_session(client_key)
            .expect("editor client has a session");
        let session_key = session
            .key()
            .expect("editor session is registered");
        let winlink_key = session
            .current_key()
            .expect("editor session has a current link");
        let winlink = registry
            .winlink(winlink_key)
            .expect("editor link is live");
        let window_key = winlink
            .window_key()
            .expect("editor link has a window");
        let window = registry
            .window(window_key)
            .expect("editor window is live");
        if window
            .modal_key()
            .is_some()
        {
            return None;
        }
        // 90% of the window, centered. The half-size cannot exceed the window's half-size.
        let size = window.size();
        let width = size.width * 9 / 10;
        let height = size.height * 9 / 10;
        let geometry = LayoutGeometry {
            sx: width,
            sy: height,
            xoff: (size.width / 2 - width / 2) as i32,
            yoff: (size.height / 2 - height / 2) as i32,
        };
        Some((session_key, winlink_key, window_key, geometry))
    })?;
    let (mut file, path) = create_editor_file().ok()?;
    let mut editor_state = Box::new(SpawnEditorState {
        path: Some(path),
        pid: -1,
        callback: Rc::new(RefCell::new(Some(callback))),
    });
    // fwrite(buf, 0, 1, file) failed in the original entry; an empty input must still decline editing.
    if buffer.is_empty()
        || file
            .write_all(buffer)
            .is_err()
    {
        return None;
    }
    drop(file);
    core.windows()
        .push_zoom(window_key, false, true);
    let (layout_cell, active_pane) = core.with_registry_mut(|registry| {
        let window = registry
            .window_mut(window_key)
            .expect("editor window is live");
        (layout_floating_pane(window, None, geometry), window.active_key())
    });
    let editor = core
        .options(crate::config::options::OptionOwner::Global)
        .string(b"editor");
    let editor = c_string_bytes(editor.as_slice());
    let path = editor_state
        .path
        .as_ref()
        .expect("editor owns its temporary path");
    let mut command = Vec::with_capacity(editor.len() + path.len() + 1);
    command.extend_from_slice(editor);
    command.push(b' ');
    command.extend_from_slice(path);
    let mut context = SpawnContext {
        session: Some(session_key),
        winlink: Some(winlink_key),
        pane: active_pane,
        layout_cell: Some(layout_cell),
        argv: vec![BString::from(command)],
        cwd: Some(BString::from(PATH_TMP.to_bytes())),
        flags: SpawnFlags::FLOATING | SpawnFlags::MODAL | SpawnFlags::FLOATOVERZOOM,
        ..Default::default()
    };
    let pane = spawn_pane(core, &mut context, None, Some(client_key));
    core.windows()
        .pop_zoom(window_key);
    let pane_key = pane.ok()?;
    core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane_key)
            .expect("editor pane is live");
        pane.options_mut()
            .set_number(b"remain-on-exit", 0);
        editor_state.pid = pane.pid();
        let cancellation_handle = editor_state.cancellation_handle();
        pane.install_editor(editor_state);
        Some(cancellation_handle)
    })
}

// Isolates the exclusive temporary-file creation boundary from editor-pane setup.
fn create_editor_file() -> io::Result<(std::fs::File, BString)> {
    const ALPHABET: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut name = *b"/tmp/tmux.XXXXXXXX";
    let mut options = std::fs::OpenOptions::new();
    options
        .read(true)
        .write(true);
    options
        .create_new(true)
        .mode(0o600);
    // glibc's TMP_MAX bounds collision retries; only a collision retries creation.
    for _ in 0..238_328 {
        let mut random = [0; 8];
        let mut filled = 0;
        while filled < random.len() {
            match rustix::rand::getrandom(&mut random[filled..], rustix::rand::GetRandomFlags::empty())
                .map_err(io::Error::from)
            {
                Ok(length) => filled += length,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
        for (character, random) in name[10..]
            .iter_mut()
            .zip(random)
        {
            *character = ALPHABET[usize::from(random) % ALPHABET.len()];
        }
        let path = std::path::Path::new(std::ffi::OsStr::from_bytes(&name));
        let file = match options.open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        // OpenOptions sets CLOEXEC; mkstemp did not, even though the editor closes this fd before fork.
        if let Err(error) = rustix::io::fcntl_setfd(&file, rustix::io::FdFlags::empty()) {
            let _ = std::fs::remove_file(path);
            return Err(error.into());
        }
        return Ok((file, BString::from(name.as_slice())));
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Message;
    use bstr::ByteSlice;

    mod editor_file {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        /// Given editor input, when its temporary file is created, then the name, mode and bytes retain mkstemp's contract.
        #[test]
        fn exclusive_file_has_eight_alphanumeric_characters_and_private_permissions() {
            // Given / When
            let (mut file, path_bytes) = create_editor_file().expect("create editor file");
            let owner = SpawnEditorState {
                path: Some(path_bytes.clone()),
                pid: -1,
                callback: Rc::new(RefCell::new(None)),
            };
            let path = std::path::Path::new(std::ffi::OsStr::from_bytes(&path_bytes));
            // Then
            assert_eq!(path.parent(), Some(std::path::Path::new("/tmp")));
            let name = path
                .file_name()
                .unwrap()
                .as_bytes();
            let suffix = name
                .strip_prefix(b"tmux.")
                .expect("editor filename prefix");
            assert_eq!(suffix.len(), 8, "editor filename: {path:?}");
            assert!(
                suffix
                    .iter()
                    .all(u8::is_ascii_alphanumeric),
                "editor filename: {path:?}"
            );
            assert_eq!(
                file.metadata()
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
            let collision = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path);
            assert!(collision.is_err());
            file.write_all(b"raw-\xff\0")
                .unwrap();
            assert_eq!(std::fs::read(path).unwrap(), b"raw-\xff\0");
            drop(file);
            drop(owner);
            assert!(!path.exists(), "editor temporary file survived its owner");
        }
    }

    mod request_arguments {
        use super::*;
        use crate::command::arguments::{ArgString, ArgumentParseSpec};

        /// Given raw positional words, when arguments are replaced, then bytes and empty words survive without stale words.
        #[test]
        fn replacing_arguments_keeps_raw_and_empty_words() {
            // Given
            let spec = ArgumentParseSpec {
                template: c"",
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
            context.set_arguments(&arguments);
            // Then
            assert_eq!(context.argv, [BString::from(b"\xff"), BString::default()]);
            // When
            context.set_arguments(&Args::default());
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
        use crate::terminal::input::test_support::PaneFixture;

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
            fixture
                .core()
                .with_registry_mut(|registry| {
                    let pane = registry
                        .pane_mut(fixture.pane())
                        .unwrap();
                    pane.set_argv(Vec::new());
                    pane.set_shell(BString::from(b"/bin/sh"));
                    pane.set_cwd(BString::from(b"/"));
                });
            let mut blocked = SigSet::empty();
            blocked.add(Signal::SIGUSR1);
            let mut original = SigSet::empty();
            sigprocmask(SigmaskHow::SIG_BLOCK, Some(&blocked), Some(&mut original)).unwrap();
            let expected = SigSet::thread_get_mask().unwrap();
            let mut context = context_for(&fixture);
            context.flags = SpawnFlags::RESPAWN | SpawnFlags::KILL | SpawnFlags::EMPTY;
            // When
            let result = spawn_pane(fixture.core(), &mut context, None, None);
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
                sinks.push(Events::new(core).add_sink(name, move |event| {
                    event
                        .core()
                        .with_registry(|registry| {
                            assert!(
                                registry
                                    .window_keys()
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
                }));
            }

            // When
            let link = spawn_window(core, &mut context, None, None).unwrap();
            let (window_key, pane_key) = core.with_registry(|registry| {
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
                assert_eq!(pane.argv(), [BString::from(b"command-\xfe\0stored")], "stored argv changed");
                assert_eq!(
                    pane.cwd()
                        .unwrap(),
                    b"/cwd-\xff",
                    "cwd crossed its NUL boundary"
                );
                assert!(
                    pane.descriptor()
                        .is_none(),
                    "empty pane acquired a PTY"
                );
                assert!(
                    pane.flags()
                        .contains(crate::mux::window::PaneFlags::EMPTY),
                    "empty flag lost"
                );
                assert!(
                    !pane
                        .base()
                        .mode()
                        .contains(ScreenMode::CURSOR),
                    "empty pane kept its cursor"
                );
                assert!(
                    pane.base()
                        .mode()
                        .contains(ScreenMode::CRLF),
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
                Events::new(core).remove_sink(sink);
            }
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .unwrap();
                pane.output_offset_mut()
                    .used = 17;
                pane.set_base_offset(23);
                pane.insert_flags(
                    crate::mux::window::PaneFlags::STATUSREADY | crate::mux::window::PaneFlags::STATUSDRAWN,
                );
            });
            context.flags = SpawnFlags::EMPTY | SpawnFlags::RESPAWN | SpawnFlags::DETACHED;
            assert_eq!(spawn_window(core, &mut context, None, None).unwrap(), link, "respawn replaced its link");

            // Then
            core.with_registry(|registry| {
                let window = registry
                    .window(window_key)
                    .unwrap();
                let pane = registry
                    .pane(pane_key)
                    .unwrap();
                assert_eq!(window.active_key(), Some(pane_key), "respawn replaced its retained pane");
                assert_eq!(
                    pane.output_offset()
                        .used,
                    0,
                    "respawn retained its output offset"
                );
                assert_eq!(pane.base_offset(), 0, "respawn retained its base offset");
                assert_eq!(
                    pane.pipe_offset()
                        .used,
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
                    pane.input_parser_owner()
                        .is_some(),
                    "respawn failed to install its parser"
                );
                assert_eq!(
                    pane.argv(),
                    [BString::from(b"command-\xfe\0stored")],
                    "respawn replaced stored argv"
                );
                assert_eq!(
                    pane.cwd()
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
                spawn_window(fixture.core(), &mut context, None, None)
                    .unwrap_err()
                    .message(),
                b"index 0 in use"
            );
            fixture
                .core()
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
                        registry
                            .window_keys()
                            .count(),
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
                core.with_registry_mut(|registry| {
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
                    spawn_window(core, &mut context, None, None).unwrap();
                }

                // When
                context.set_index(None);
                let link = spawn_window(core, &mut context, None, None).unwrap();

                // Then
                core.with_registry(|registry| {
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
            let link = spawn_window(core, &mut context, None, None).unwrap();

            // Then
            assert_ne!(link, old_link, "kill retained the old link");
            core.with_registry(|registry| {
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
                assert_eq!(
                    registry
                        .window_keys()
                        .count(),
                    1,
                    "kill retained the old window"
                );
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
                spawn_pane(core, &mut context, None, None)
                    .unwrap_err()
                    .message(),
                b"modal pane must be floating"
            );
            core.with_registry_mut(|registry| {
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
                spawn_pane(core, &mut context, None, None)
                    .unwrap_err()
                    .message(),
                b"window already has a modal pane"
            );
            let client = core.with_registry(|registry| registry.client_keys()[0]);
            assert!(
                spawn_editor(core, client, b"raw-\xff", Box::new(|_, _| panic!("rejected editor ran")))
                    .is_none()
            );
            core.with_registry(|registry| {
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
            let mut pane = Pane::empty();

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
            assert_eq!(command.argv[0].to_bytes(), b"program-\xff", "exec program changed");
            assert_eq!(command.argv[1].to_bytes(), b"value", "exec argument crossed its NUL boundary");
            assert_eq!(
                command
                    .cwd
                    .to_bytes(),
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
            let mut pane = Pane::empty();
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
            let mut pane = Pane::empty();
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
            let mut pane = Pane::empty();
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

        /// Given a cancelled editor, when its pane completes twice, then the callback is never delivered.
        #[test]
        fn cancelled_editor_is_removed_without_delivery() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut pane = Box::new(Pane::empty());
            let editor = Box::new(SpawnEditorState {
                path: None,
                pid: 42,
                callback: Rc::new(RefCell::new(Some(Box::new(|_, _| panic!("cancelled editor delivered"))))),
            });
            spawn_cancel_editor(Some(&editor));
            pane.install_editor(editor);
            let key = core.with_registry_mut(|registry| registry.insert_pane(pane));

            // When
            core.panes()
                .finish_editor(key);
            core.panes()
                .finish_editor(key);

            // Then
            core.with_registry_mut(|registry| {
                assert!(
                    registry
                        .pane_mut(key)
                        .unwrap()
                        .editor_mut()
                        .is_none()
                )
            });
        }

        /// Given an editor-owned raw file, when a cancellation handle is dropped, then only the
        /// owning state removes the path and binary contents remain readable until that point.
        #[test]
        fn cancellation_handle_does_not_unlink_the_editors_file() {
            // Given
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
            std::fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("mux-editor-owner-{}.txt", std::process::id()));
            std::fs::write(&path, b"raw\0\xff\n").unwrap();
            let editor = SpawnEditorState {
                path: Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                pid: 42,
                callback: Rc::new(RefCell::new(None)),
            };

            // When
            drop(editor.cancellation_handle());

            // Then
            assert_eq!(
                editor
                    .read_buffer()
                    .unwrap(),
                b"raw\0\xff\n",
                "editor contents changed"
            );
            assert!(path.exists(), "cancellation handle unlinked the owned path");
            drop(editor);
            assert!(!path.exists(), "editor owner did not unlink its path");
        }

        /// Given a successful editor with raw file bytes, when it finishes, then completion runs once,
        /// after the pane releases editor ownership and every registry borrow has ended.
        #[test]
        fn completion_transfers_bytes_once_and_allows_registry_reentry() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
            std::fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("mux-editor-{}.txt", std::process::id()));
            let expected = b"edited\0raw-\xff\n";
            std::fs::write(&path, expected).unwrap();
            let key = core.with_registry_mut(|registry| registry.insert_pane(Box::new(Pane::empty())));
            let received = Rc::new(RefCell::new(Vec::new()));
            let output = Rc::clone(&received);
            let editor = Box::new(SpawnEditorState {
                path: Some(BString::from(
                    path.as_os_str()
                        .as_bytes(),
                )),
                pid: 42,
                callback: Rc::new(RefCell::new(Some(Box::new(move |core, bytes| {
                    assert!(
                        core.with_registry_mut(|registry| registry
                            .pane_mut(key)
                            .unwrap()
                            .editor_mut()
                            .is_none()),
                        "editor remained installed during completion"
                    );
                    output
                        .borrow_mut()
                        .push(bytes);
                })))),
            });
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.install_editor(editor);
                pane.record_exit_status(0);
                assert!(
                    pane.flags()
                        .contains(
                            crate::mux::window::PaneFlags::STATUSREADY | crate::mux::window::PaneFlags::EXITED
                        ),
                    "wait status did not commit both exit flags"
                );
            });

            // When
            core.panes()
                .finish_editor(key);
            core.panes()
                .finish_editor(key);

            // Then
            assert_eq!(*received.borrow(), [expected.to_vec()], "completion bytes or count changed");
            assert!(!path.exists(), "editor temporary file survived completion");
        }

        /// Given an editor without a successful child status, when it finishes, then its callback gets
        /// an empty replacement without opening its nonexistent file.
        #[test]
        fn failed_editor_delivers_an_empty_replacement() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let received = Rc::new(RefCell::new(None));
            let output = Rc::clone(&received);
            let mut pane = Box::new(Pane::empty());
            pane.install_editor(Box::new(SpawnEditorState {
                path: Some(BString::from(b"/nonexistent/mux-editor")),
                pid: 42,
                callback: Rc::new(RefCell::new(Some(Box::new(move |_, bytes| {
                    *output.borrow_mut() = Some(bytes)
                })))),
            }));
            let key = core.with_registry_mut(|registry| registry.insert_pane(pane));

            // When
            core.panes()
                .finish_editor(key);

            // Then
            assert_eq!(*received.borrow(), Some(Vec::new()), "failed editor did not complete empty");
        }
    }

    mod environment_composition {
        use super::*;
        use crate::app::driver::RoleDriver;
        use crate::app::server_client::test_support::identify_environment;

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
            let mut driver = RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
            let client = crate::control::test_support::queued_client(
                driver
                    .io_context()
                    .core(),
            );
            let mut environment = Environment::default();
            environment.set(b"PATH", b"request", true);
            identify_environment(&mut driver, client, b"PATH=/bin/\xff\0");
            let core = driver
                .io_context()
                .core();

            // When / Then
            environment.inherit_spawn_path(core, Some(client));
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
            let core = crate::app::core::test_support::test_core();
            let client = crate::control::test_support::queued_client(&core);
            let mut environment = Environment::default();
            environment.set(b"PATH", b"request", false);

            // When / Then
            for client in [None, Some(client)] {
                environment.inherit_spawn_path(&core, client);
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
                .to_bytes(),
            b"/bin/sh"
        );
        assert_eq!(
            command
                .cwd
                .to_bytes(),
            b"/cwd-\xfe"
        );
        assert_eq!(command.argv[0].to_bytes(), b"printf");
        assert_eq!(command.argv[1].to_bytes(), b"raw-\xff");
        let words: SmallVec<[&CStr; 4]> = command
            .argv
            .iter()
            .map(|argument| argument.as_c_str())
            .collect();
        let prepared = PreparedArgv::from_words(&words);
        let entries = prepared
            .child_view()
            .entries();
        assert_eq!(entries.len(), words.len() + 1);
        assert_eq!(&entries[..words.len()], &[words[0].as_ptr(), words[1].as_ptr()]);
        assert!(entries[words.len()].is_null());
    }

    #[test]
    fn relative_cwd_keeps_empty_and_non_utf8_path_semantics() {
        assert_eq!(make_absolute_cwd(BString::default(), b"/base"), b"/base");
        assert_eq!(make_absolute_cwd(BString::from(b"cwd-\xff"), b"/base/"), b"/base//cwd-\xff");
    }

    #[test]
    fn cancelling_an_editor_clears_its_shared_callback() {
        let editor = SpawnEditorState {
            path: None,
            pid: 42,
            callback: Rc::new(RefCell::new(Some(Box::new(|_, _| panic!("cancelled callback ran"))))),
        };
        let cancellation_handle = editor.cancellation_handle();

        spawn_cancel_editor(Some(&cancellation_handle));

        assert!(
            editor
                .take_callback()
                .is_none()
        );
        assert_eq!(cancellation_handle.pid(), 42);
    }
}
