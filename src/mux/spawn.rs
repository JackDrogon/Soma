#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::io::{self, Read, Write};
use std::os::fd::{FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;
use std::sync::Weak;
use std::{mem, ptr};

use bstr::BString;
use smallvec::SmallVec;

use crate::app::core::CoreState;
use crate::app::driver::IoContext;
use crate::app::server_client::{server_client_get_cwd, server_client_remove_pane};
use crate::command::arguments::{ArgValue, Args};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, cmd_log_argv, cmd_stringify_words};
use crate::command::cmd_find::FindFlags;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_queue::QueueItemId;
use crate::config::options::{OptionOwner, number as option_number, string as option_string};
use crate::environment::Environment;
use crate::format::FormatTree;
use crate::mux::layout::{layout_assign_pane, layout_close_pane, layout_floating_pane, layout_init};
use crate::mux::model::{ClientKey, LayoutNodeKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::mux::names::default_window_name;
pub use crate::mux::session::Session;
pub use crate::mux::window::LayoutGeometry;

pub use crate::mux::window::{Pane, WinLink};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::pane::{PaneSpawnData, pane_child_exec};
use crate::process::{
    ChildArgv, ChildCString, ChildEnvp, ExecSignalState, PreparedArgv, PreparedEnvironment, PreparedShellArgv0,
    PwdMode,
};

use crate::events::{Events, Notification, NotificationData};
use crate::mux::resize::default_window_size;

use crate::mux::window::{
    window_add_ref, window_destroy_panes, window_pane_reset_mode_all, window_pane_resize, window_pop_zoom,
    window_push_zoom, window_redraw_active_switch, window_remove_pane, window_remove_ref,
    window_set_active_pane, winlink_remove, winlink_set_window,
};
use crate::ui::window_border::window_set_fill_cells;

use crate::app::log::LogBytes;
use crate::app::tmux::{checkshell, find_home_for_core};
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::compat::fdforkpty::{INT_MAX, fdforkpty};
use crate::platform::libc_bindings::{__errno_location, chdir, getcwd, strerror};
pub use crate::platform::libc_bindings::{SIGHUP, cc_t, winsize};
use crate::terminal::screen::ScreenMode;

type PendingEditorCallback = Box<dyn FnOnce(&CoreState, Vec<u8>)>;

pub struct SpawnEditorState {
    path: Option<BString>,
    pid: i32,
    callback: Rc<RefCell<Option<PendingEditorCallback>>>,
}

impl SpawnEditorState {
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
        let mut file = std::fs::File::open(path)?;
        let length = file
            .metadata()?
            .len() as usize;
        let mut buffer = Vec::new();
        buffer
            .try_reserve_exact(length)
            .map_err(io::Error::other)?;
        buffer.resize(length, 0);
        // Read the sampled size exactly: a truncated file discards the whole replacement, as before.
        file.read_exact(&mut buffer)?;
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
    pub layout_cell: Option<LayoutNodeKey>,
    pub name: Option<BString>,
    pub argv: Vec<BString>,
    pub environment: Environment,
    pub index: i32,
    pub cwd: Option<BString>,
    pub flags: i32,
}

impl SpawnContext {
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
        self.session = session.and_then(|session| session.key);
    }

    /// Records the spawning winlink.
    pub fn set_winlink(&mut self, winlink: Option<&WinLink>) {
        self.winlink = winlink.and_then(|winlink| winlink.key);
    }

    /// Records the pane used for respawn or placement.
    pub fn set_pane(&mut self, pane: Option<&Pane>) {
        self.pane = pane.and_then(|pane| pane.key);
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
            pane.argv
                .clear();
            let command_length = c_string_bytes(&command).len();
            command.truncate(command_length);
            if !command.is_empty() {
                pane.argv
                    .push(command);
            }
        } else if !self
            .argv
            .is_empty()
        {
            pane.argv = mem::take(&mut self.argv);
        }
        if let Some(mut cwd) = cwd {
            let cwd_length = c_string_bytes(&cwd).len();
            cwd.truncate(cwd_length);
            pane.cwd = Some(cwd);
        }
    }
}
pub use crate::platform::libc_bindings::{_PATH_BSHELL, _PATH_DEFPATH, _PATH_TMP};
pub const WINDOW_ZOOMED: i32 = 0x8;
pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;

pub const SPAWN_KILL: i32 = 0x1;
pub const SPAWN_DETACHED: i32 = 0x2;
pub const SPAWN_RESPAWN: i32 = 0x4;
pub const SPAWN_NONOTIFY: i32 = 0x10;
pub const SPAWN_EMPTY: i32 = 0x40;
pub const SPAWN_ZOOM: i32 = 0x80;
pub const SPAWN_FLOATING: i32 = 0x100;
pub const SPAWN_MODAL: i32 = 0x800;
pub const SPAWN_FLOATOVERZOOM: i32 = 0x1000;

bitflags::bitflags! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct SpawnFlags: i32 {
        const KILL = SPAWN_KILL;
        const DETACHED = SPAWN_DETACHED;
        const RESPAWN = SPAWN_RESPAWN;
        const NONOTIFY = SPAWN_NONOTIFY;
        const EMPTY = SPAWN_EMPTY;
        const ZOOM = SPAWN_ZOOM;
        const FLOATING = SPAWN_FLOATING;
        const MODAL = SPAWN_MODAL;
        const FLOATOVERZOOM = SPAWN_FLOATOVERZOOM;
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
            argv.push(build_c_string_or_fatal(|output| output.bytes(argument)));
        }
        Self {
            shell: build_c_string_or_fatal(|output| output.bytes(shell)),
            cwd: build_c_string_or_fatal(|output| output.bytes(cwd)),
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
            window_remove_ref(&core, self.window, b"respawn request");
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
    pins: RespawnModelPins,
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
                    .environ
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

fn cause_message(prefix: &[u8], name: &[u8], suffix: &[u8]) -> CString {
    build_c_string_or_fatal(|out| {
        out.bytes(prefix);
        out.bytes(name);
        out.bytes(suffix);
    })
}

pub(crate) fn prepare_respawn_request(
    core: &CoreState,
    item: QueueItemId,
    mut context: SpawnContext,
    target: RespawnTarget,
) -> Result<OwnedRespawnRequest, BString> {
    // Preparing the request pins the session and window; the link itself is only read.
    let session_key = context
        .session_key()
        .expect("respawn session is registered");
    let winlink_key = context
        .winlink_key()
        .expect("respawn winlink is registered");
    let flags = SpawnFlags::from_bits_retain(context.flags);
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
        (window_key, winlink.idx, has_running_pane)
    });
    let session_name = core.with_registry(|registry| {
        registry
            .session(session_key)
            .expect("respawn session is live")
            .name
            .clone()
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
                let suffix = format!(":{window_index}.{pane_index} still active");
                let cause =
                    BString::from(cause_message(b"pane ", &session_name, suffix.as_bytes()).into_bytes());
                return Err(cause);
            }
            Some(
                context
                    .pane_key()
                    .expect("respawn pane is registered"),
            )
        }
        RespawnTarget::Window => {
            if !flags.contains(SpawnFlags::KILL) && has_running_pane {
                let suffix = format!(":{window_index} still active");
                let cause =
                    BString::from(cause_message(b"window ", &session_name, suffix.as_bytes()).into_bytes());
                return Err(cause);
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
    window_add_ref(core, window_key, b"respawn request");

    let request = OwnedRespawnRequest {
        item,
        pins: RespawnModelPins {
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
                .windows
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
            index: -1,
            cwd: request
                .cwd
                .take(),
            flags: request
                .flags
                .bits(),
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
                    pane.flags
                        .insert(crate::mux::window::PaneFlags::REDRAW);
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
        Err(BString::from(b"target no longer exists"))
    };
    if let Err(cause) = result {
        core.command_queues()
            .item(request.item)
            .error_fmt(|message| {
                message.bytes(
                    if request
                        .pane
                        .is_some()
                    {
                        b"respawn pane failed: ".as_slice()
                    } else {
                        b"respawn window failed: ".as_slice()
                    },
                );
                message.bytes(&cause);
            });
        return Err(CmdError);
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
    io.core()
        .command_queues()
        .item(item)
        .error_fmt(|message| {
            message.bytes(if respawning_pane {
                b"respawn pane failed: target no longer exists".as_slice()
            } else {
                b"respawn window failed: target no longer exists".as_slice()
            });
        });
    drop(request);
    io.core()
        .command_queues()
        .complete_pending(item, Err(CmdError), io)
}

fn spawn_log(core: &CoreState, from: &str, context: &SpawnContext) {
    let name: &[u8] = match &context.name {
        Some(name) => name,
        None => b"none",
    };
    crate::log_debug!("{from}: name={}, flags={:#x}", LogBytes::new(name), context.flags);

    let (session_id, window_index, pane_id) = core.with_registry(|registry| {
        let session = registry
            .session(
                context
                    .session_key()
                    .expect("spawn session is registered"),
            )
            .expect("spawn session is live");
        let winlink = context
            .winlink_key()
            .and_then(|key| registry.winlink(key));
        let pane = context
            .pane_key()
            .and_then(|key| registry.pane(key));
        (
            session
                .id
                .get(),
            winlink.map(|winlink| winlink.idx),
            pane.map(|pane| {
                pane.id
                    .get()
            }),
        )
    });
    match (window_index, pane_id) {
        (Some(window_index), Some(pane_id)) => crate::log_debug!(
            "{from}: s=${session_id} wl={} wp0=%{} idx={}",
            window_index,
            pane_id,
            context.index
        ),
        (Some(window_index), None) => {
            crate::log_debug!("{from}: s=${session_id} wl={} wp0=none idx={}", window_index, context.index)
        }
        (None, Some(pane_id)) => {
            crate::log_debug!("{from}: s=${session_id} wl=none wp0=%{} idx={}", pane_id, context.index)
        }
        (None, None) => crate::log_debug!("{from}: s=${session_id} wl=none wp0=none idx={}", context.index),
    }
}
fn spawn_fire_pane_created(core: &CoreState, context: &SpawnContext, pane_key: PaneKey) {
    let mut target = FindState::default();
    let winlink_key = context
        .winlink_key()
        .expect("spawn link must be registered");
    target.fill_from_winlink_pane(core, winlink_key, pane_key, FindFlags::empty());
    let mut payload = NotificationData::new();
    payload.set_target_keys(core, &target);
    payload.set_session_key(
        core,
        b"session",
        context
            .session_key()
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
            pane.argv
                .iter()
                .map(|argument| argument.as_slice()),
        );
        if !command.is_empty() {
            payload.set(b"pane_command", &command);
        } else if let Some(shell) = &pane.shell {
            payload.set(b"pane_command", shell);
        }
        if let Some(cwd) = &pane.cwd {
            payload.set(b"pane_current_path", cwd);
        }
        (
            pane.window_key()
                .expect("created pane must have a window"),
            winlink.idx,
        )
    });
    payload.set_window_key(core, b"window", window);
    payload.set_int(b"window_index", index);
    payload.set_pane_key(core, b"pane", pane_key);
    payload.set_int(b"created_empty", (context.flags & SPAWN_EMPTY != 0) as i32);
    payload.set_int(b"created_respawn", (context.flags & SPAWN_RESPAWN != 0) as i32);
    Events::new(core).fire(Notification::PaneCreated(payload));
}
/// Creates or respawns a window; model borrows end before layout, process and notification effects.
pub(crate) fn spawn_window(
    core: &CoreState,
    context: &mut SpawnContext,
    item: Option<QueueItemId>,
    client: Option<ClientKey>,
) -> Result<WinLinkKey, BString> {
    let session_key = context
        .session_key()
        .expect("spawn session is registered");
    let session_owner = OptionOwner::Session(session_key);
    let mut flags = SpawnFlags::from_bits_retain(context.flags);
    let is_respawn = flags.contains(SpawnFlags::RESPAWN);
    let mut index = context.index;
    spawn_log(core, "spawn_window", context);

    // Respawn retains the first pane, with layout teardown committed before pane destruction.
    let (winlink_key, window_key) = if is_respawn {
        let winlink_key = context
            .winlink_key()
            .expect("respawn link is registered");
        let (window_key, retained_key) = core.with_registry(|registry| {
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
                Some(format!(":{} still active", winlink.idx))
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
                Some(format!(":{} close pending", winlink.idx))
            } else {
                None
            };
            if let Some(suffix) = error {
                return Err(BString::from(
                    cause_message(b"window ", &session.name, suffix.as_bytes()).into_bytes(),
                ));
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
            window
                .panes
                .remove(0);
            window.remove_layout(false)
        });
        crate::mux::layout::LayoutTree::clear_pane_cells(core, &detached_panes);
        window_destroy_panes(core, window_key);
        let size = core.with_registry_mut(|registry| {
            let window = registry
                .window_mut(window_key)
                .expect("respawn window is live");
            window
                .panes
                .push(retained_key);
            crate::geometry::Size {
                width: window.sx,
                height: window.sy,
            }
        });
        window_pane_resize(core, retained_key, size);
        layout_init(core, window_key, retained_key);
        core.with_registry_mut(|registry| {
            registry
                .window_mut(window_key)
                .expect("respawn window is live")
                .set_active(None)
        });
        window_set_active_pane(core, window_key, retained_key, false);
        (winlink_key, window_key)
    } else {
        if index != -1 {
            let old_link = core.with_registry(|registry| {
                registry
                    .session(session_key)
                    .expect("spawn session is live")
                    .winlink_at_index(index)
            });
            if let Some(link) = old_link {
                if !flags.contains(SpawnFlags::KILL) {
                    return Err(BString::from(format!("index {index} in use")));
                }
                core.with_registry_mut(|registry| {
                    registry
                        .winlink_mut(link)
                        .expect("unlinked winlink is live")
                        .flags &= !WINLINK_ALERTFLAGS;
                });
                Events::new(core)
                    .fire(Notification::WindowUnlinked(NotificationData::for_winlink_key(core, link)));
                core.with_registry_mut(|registry| {
                    registry
                        .winlinks_mut()
                        .remove_history(session_key, link)
                });
                winlink_remove(core, link, None);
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
                    context.flags &= !SPAWN_DETACHED;
                    flags.remove(SpawnFlags::DETACHED);
                }
            }
        }
        if index == -1 {
            index = (-1 - option_number(core, session_owner, b"base-index")) as i32;
        }
        context.winlink = core.with_registry_mut(|registry| {
            registry
                .winlinks_mut()
                .add_winlink(session_key, index, core.handle())
        });
        let Some(winlink_key) = context.winlink_key() else {
            return Err(BString::from(format!("couldn't add window {index}")));
        };
        let size = default_window_size(core, client, session_key, None, -1);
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
                session.curw = Some(winlink_key);
            }
            registry
                .window_mut(window_key)
                .expect("new window is live")
                .latest = client;
        });
        winlink_set_window(core, winlink_key, window_key);
        (winlink_key, window_key)
    };

    context.flags |= SPAWN_NONOTIFY;
    if let Err(cause) = spawn_pane(core, context, item, client) {
        if !is_respawn {
            winlink_remove(core, winlink_key, None);
        }
        return Err(cause);
    }
    if !is_respawn {
        if let Some(name) = &context.name {
            core.with_registry_mut(|registry| {
                let window = registry
                    .window_mut(window_key)
                    .expect("spawned window is live");
                window
                    .name
                    .clone_from(name);
                window
                    .options
                    .set_number(b"automatic-rename", 0);
            });
        } else {
            let name = default_window_name(core, window_key);
            core.with_registry_mut(|registry| {
                registry
                    .window_mut(window_key)
                    .expect("spawned window is live")
                    .name = name
            });
        }
        window_set_fill_cells(core, window_key);
    }
    if !flags.contains(SpawnFlags::DETACHED) {
        let window_index = core.with_registry(|registry| {
            registry
                .winlink(winlink_key)
                .expect("spawned link is live")
                .idx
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
) -> Result<PaneKey, BString> {
    let flags = SpawnFlags::from_bits_retain(context.flags);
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
            winlink.idx,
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
    spawn_log(core, "spawn_pane", context);
    if flags.contains(SpawnFlags::MODAL) {
        if !flags.contains(SpawnFlags::FLOATING) {
            return Err(BString::from(b"modal pane must be floating"));
        }
        if has_modal {
            return Err(BString::from(b"window already has a modal pane"));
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
            let suffix = format!(":{window_index}.{pane_index} still active");
            return Err(core.with_registry(|registry| {
                let session = registry
                    .session(session_key)
                    .expect("spawn session is live");
                BString::from(cause_message(b"pane ", &session.name, suffix.as_bytes()).into_bytes())
            }));
        }
        if close_pending {
            let suffix = format!(":{window_index}.0 close pending");
            return Err(core.with_registry(|registry| {
                let session = registry
                    .session(session_key)
                    .expect("spawn session is live");
                BString::from(cause_message(b"pane ", &session.name, suffix.as_bytes()).into_bytes())
            }));
        }
        window_pane_reset_mode_all(core, pane_key);
        let input = core.with_registry_mut(|registry| {
            let pane = registry
                .pane_mut(pane_key)
                .expect("respawn pane is live");
            pane.base_mut()
                .reinit(core, false);
            let input = pane
                .ictx
                .take();
            pane.offset
                .used = 0;
            pane.base_offset = 0;
            pane.pipe_offset
                .used = 0;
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
                    .flags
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
                .flags
                .remove(crate::mux::window::PaneFlags::STATUSREADY | crate::mux::window::PaneFlags::STATUSDRAWN);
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
                    .layout
                    .set_floating(cell.expect("pane must have a layout cell"), true);
            }
            let zoomed = window.flags & WINDOW_ZOOMED != 0;
            let pane = registry
                .pane_mut(pane_key)
                .expect("spawn pane is live");
            if flags.contains(SpawnFlags::FLOATOVERZOOM) {
                pane.flags
                    .insert(crate::mux::window::PaneFlags::FLOATOVERZOOM);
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
        pane.id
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
        child.set(b"PATH", c_string_bytes(&_PATH_DEFPATH.map(|byte| byte as u8)), false);
    }
    if !flags.contains(SpawnFlags::RESPAWN) {
        let mut shell = option_string(core, session_owner, b"default-shell");
        if !checkshell(&shell) {
            shell = BString::from(c_string_bytes(&_PATH_BSHELL.map(|byte| byte as u8)));
        }
        let shell_length = c_string_bytes(&shell).len();
        shell.truncate(shell_length);
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("spawn pane is live")
                .shell = Some(shell)
        });
    }
    let command = core.with_registry(|registry| {
        let pane = registry
            .pane(pane_key)
            .expect("spawn pane is live");
        let shell = pane
            .shell
            .as_ref()
            .expect("spawned pane has a shell");
        let cwd = pane
            .cwd
            .as_ref()
            .expect("spawned pane has a cwd");
        child.set(b"SHELL", shell.as_slice(), false);
        crate::log_debug!("spawn_pane: shell={}", LogBytes::new(shell));
        let command = SpawnCommand::new(shell, cwd, &pane.argv);
        if !pane
            .argv
            .is_empty()
        {
            crate::log_debug!(
                "spawn_pane: cmd={}",
                LogBytes::new(&cmd_stringify_words(
                    pane.argv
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
    spawn_fire_pane_created(core, context, pane_key);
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
        window_redraw_active_switch(core, window_key, pane_key);
        window_set_active_pane(core, window_key, pane_key, !flags.contains(SpawnFlags::NONOTIFY));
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
            window_set_active_pane(core, window_key, pane_key, !flags.contains(SpawnFlags::NONOTIFY));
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
) -> Result<Option<OwnedFd>, BString> {
    let (mut size, session_cc) = core.with_registry(|registry| {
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
        let columns = grid.width as u16;
        let rows = grid.height as u16;
        let size = winsize {
            ws_col: columns,
            ws_row: rows,
            // A large cell-pixel size times the terminal dimension can exceed winsize's 16-bit fields.
            ws_xpixel: (window.xpixel as u16).wrapping_mul(columns),
            ws_ypixel: (window.ypixel as u16).wrapping_mul(rows),
        };
        (
            size,
            session
                .tio
                .as_ref()
                .map(|termios| termios.c_cc),
        )
    });
    let shell = command
        .shell
        .as_ptr();
    let cwd = command
        .cwd
        .as_ptr();
    let pane_argv: SmallVec<[&CStr; 4]> = command
        .argv
        .iter()
        .map(|argument| argument.as_c_str())
        .collect();
    // SAFETY: C buffers and prepared exec views are owned until fork completes. The child immediately
    // enters the allocation-free trampoline; only the parent accesses the registry or wraps the PTY fd.
    unsafe {
        let signal_state = ExecSignalState::block_all();
        let mut pane_fd = -1;
        if flags.contains(SpawnFlags::EMPTY) {
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(pane_key)
                    .expect("spawn pane is live");
                pane.flags
                    .insert(crate::mux::window::PaneFlags::EMPTY);
                pane.base_mut()
                    .mode
                    .remove(ScreenMode::CURSOR);
                pane.base_mut()
                    .mode
                    .insert(ScreenMode::CRLF);
            });
        } else {
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane_key)
                    .expect("spawn pane is live")
                    .flags
                    .remove(crate::mux::window::PaneFlags::EMPTY);
            });
            let prepared_environment = PreparedEnvironment::prepare(child).ok();
            let prepared_argv0 = if pane_argv.is_empty() {
                PreparedShellArgv0::prepare(shell, true).ok()
            } else if pane_argv.len() == 1 {
                PreparedShellArgv0::prepare(shell, false).ok()
            } else {
                None
            };
            let argv0_view = if pane_argv.len() <= 1 {
                prepared_argv0
                    .as_ref()
                    .map(PreparedShellArgv0::child_view)
                    .unwrap_or_else(|| {
                        ChildCString::failed(Some(
                            command
                                .shell
                                .as_c_str(),
                        ))
                    })
            } else {
                ChildCString::borrowed(None)
            };
            let shell_command = if pane_argv.len() == 1 {
                pane_argv[0]
                    .as_ptr()
                    .cast_mut()
            } else {
                ptr::null_mut()
            };
            let mut shell_argv = [
                argv0_view
                    .pointer()
                    .cast_mut(),
                c"-c"
                    .as_ptr()
                    .cast_mut(),
                shell_command,
            ];
            let prepared_argv = if pane_argv.is_empty() {
                PreparedArgv::prepare(1, shell_argv.as_mut_ptr()).ok()
            } else if pane_argv.len() == 1 {
                PreparedArgv::prepare(shell_argv.len() as i32, shell_argv.as_mut_ptr()).ok()
            } else {
                PreparedArgv::from_words(&pane_argv).ok()
            };
            let argv_view = prepared_argv
                .as_ref()
                .map(PreparedArgv::child_view)
                .unwrap_or_else(ChildArgv::failed);
            let key = core
                .options(crate::config::options::OptionOwner::Global)
                .number(b"backspace") as u64;
            let backspace = if key >= 0x7f { 0x7f as cc_t } else { key as cc_t };
            let home = find_home_for_core(core).map(|home| build_c_string_or_fatal(|value| value.bytes(&home)));
            let home_pointer = match home.as_ref() {
                Some(home) => home.as_ptr(),
                None => ptr::null(),
            };
            let mut saved_cwd = [0; 4096];
            let mut actual_cwd = ptr::null();
            // SAFETY: all C strings and output buffers are owned here and outlive the fork/exec boundary.
            if !getcwd(saved_cwd.as_mut_ptr(), saved_cwd.len()).is_null() {
                if chdir(cwd) == 0 {
                    actual_cwd = cwd;
                } else if !home_pointer.is_null() && chdir(home_pointer) == 0 {
                    actual_cwd = home_pointer;
                } else if chdir(c"/".as_ptr()) == 0 {
                    actual_cwd = c"/".as_ptr();
                }
            }
            let prepared_environment_variant = prepared_environment
                .as_ref()
                .and_then(|environment| {
                    let pwd = if actual_cwd.is_null() {
                        PwdMode::Preserve
                    } else {
                        PwdMode::Set(actual_cwd)
                    };
                    environment
                        .variant(pwd)
                        .ok()
                });
            let environment_view = prepared_environment_variant
                .as_ref()
                .map(|environment| environment.child_view())
                .unwrap_or_else(ChildEnvp::failed);
            let exec_program = if pane_argv.len() <= 1 {
                Some(
                    command
                        .shell
                        .as_c_str(),
                )
            } else {
                pane_argv
                    .first()
                    .copied()
            };
            let prepared_path =
                exec_program.and_then(|program| PreparedExec::prepare_path_for(program, environment_view).ok());
            let shell_fallback = CStr::from_ptr(_PATH_BSHELL.as_ptr());
            let prepared_exec = prepared_path
                .as_ref()
                .and_then(|path| PreparedExec::prepare(argv_view, environment_view, path, shell_fallback).ok());
            let pane_spawn_data = PaneSpawnData {
                exec: prepared_exec
                    .as_ref()
                    .map(ChildExec::borrowed)
                    .unwrap_or_else(ChildExec::failed),
                session_cc,
                backspace,
                signal_state,
            };
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__start!(|| crate::runtime::trace::SPAWN_PANE);
            let mut tty_name = [0; 32];
            let pid =
                fdforkpty(INT_MAX, &raw mut pane_fd, tty_name.as_mut_ptr(), ptr::null_mut(), &raw mut size);
            // The child must not touch RefCell state or any allocator after fork.
            if pid == 0 {
                pane_child_exec(&pane_spawn_data);
            }
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane_key)
                    .expect("spawn pane is live")
                    .pid = pid
            });
            if pid == -1 {
                let spawn_error = *__errno_location();
                #[cfg(feature = "usdt-probes")]
                crate::runtime::trace::probes::spawn__parent!(|| (
                    crate::runtime::trace::SPAWN_PANE,
                    -1,
                    spawn_error,
                ));
                let cause = BString::from(
                    build_c_string_or_fatal(|out| {
                        out.bytes(b"fork failed: ");
                        out.bytes(CStr::from_ptr(strerror(spawn_error)).to_bytes());
                    })
                    .into_bytes(),
                );
                if !flags.contains(SpawnFlags::RESPAWN) {
                    let pane_id = core.with_registry(|registry| {
                        registry
                            .pane(pane_key)
                            .expect("spawn pane is live")
                            .id
                    });
                    server_client_remove_pane(core, pane_id);
                    layout_close_pane(core, pane_key);
                    window_remove_pane(core, window_key, pane_key);
                }
                signal_state.restore_mask();
                return Err(cause);
            }
            let tty = BString::from(CStr::from_ptr(tty_name.as_ptr()).to_bytes());
            core.with_registry_mut(|registry| {
                registry
                    .pane_mut(pane_key)
                    .expect("spawn pane is live")
                    .tty = tty
            });
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (crate::runtime::trace::SPAWN_PANE, pid, 0,));
            if !actual_cwd.is_null()
                && chdir(saved_cwd.as_ptr()) != 0
                && (home_pointer.is_null() || chdir(home_pointer) != 0)
            {
                chdir(c"/".as_ptr());
            }
        }
        core.with_registry_mut(|registry| {
            registry
                .pane_mut(pane_key)
                .expect("spawn pane is live")
                .flags
                .remove(crate::mux::window::PaneFlags::EXITED);
        });
        signal_state.restore_mask();
        let descriptor = if pane_fd == -1 {
            None
        } else {
            Some(OwnedFd::from_raw_fd(pane_fd))
        };
        Ok(descriptor)
    }
}

pub fn spawn_cancel_editor(editor: Option<&SpawnEditorState>) {
    if let Some(editor) = editor {
        drop(editor.take_callback());
    }
}
pub fn spawn_get_editor_pid(editor: Option<&SpawnEditorState>) -> i32 {
    match editor {
        Some(editor) => editor.pid,
        None => -1,
    }
}
pub fn spawn_editor_finish(core: &CoreState, pane_key: PaneKey) {
    let editor = core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane_key)
            .expect("editor pane must be live");
        let state = pane
            .editor
            .take()?;
        Some((state, pane.flags, pane.status))
    });
    let Some((editor_state, flags, exit_status)) = editor else {
        return;
    };
    let mut status = 128 + SIGHUP;
    if flags.contains(crate::mux::window::PaneFlags::STATUSREADY) {
        if exit_status & 0x7f == 0 {
            status = (exit_status & 0xff00) >> 8;
        } else if ((exit_status & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
            status = (exit_status & 0x7f) + 128;
        }
    }
    let Some(callback) = editor_state.take_callback() else {
        return;
    };
    if status != 0 {
        callback(core, Vec::new());
        return;
    }
    // As before, an unreadable or empty editor file delivers an empty replacement.
    let buffer = editor_state
        .read_buffer()
        .unwrap_or_default();
    callback(core, buffer);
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
            .key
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
        let width = window.sx * 9 / 10;
        let height = window.sy * 9 / 10;
        let geometry = LayoutGeometry {
            sx: width,
            sy: height,
            xoff: (window.sx / 2 - width / 2) as i32,
            yoff: (window.sy / 2 - height / 2) as i32,
        };
        Some((session_key, winlink_key, window_key, geometry))
    })?;
    let (descriptor, path) = nix::unistd::mkstemp("/tmp/tmux.XXXXXXXX").ok()?;
    let mut editor_state = Box::new(SpawnEditorState {
        path: Some(BString::from(
            path.as_os_str()
                .as_bytes(),
        )),
        pid: -1,
        callback: Rc::new(RefCell::new(Some(callback))),
    });
    let mut file = std::fs::File::from(descriptor);
    // fwrite(buf, 0, 1, file) failed in the original entry; an empty input must still decline editing.
    if buffer.is_empty()
        || file
            .write_all(buffer)
            .is_err()
    {
        return None;
    }
    drop(file);
    window_push_zoom(core, window_key, false, true);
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
        index: -1,
        cwd: Some(BString::from(c_string_bytes(&_PATH_TMP.map(|byte| byte as u8)))),
        flags: SPAWN_FLOATING | SPAWN_MODAL | SPAWN_FLOATOVERZOOM,
        ..Default::default()
    };
    let pane = spawn_pane(core, &mut context, None, Some(client_key));
    window_pop_zoom(core, window_key);
    let pane_key = pane.ok()?;
    core.with_registry_mut(|registry| {
        let pane = registry
            .pane_mut(pane_key)
            .expect("editor pane is live");
        pane.options
            .set_number(b"remain-on-exit", 0);
        editor_state.pid = pane.pid;
        let cancellation_handle = editor_state.cancellation_handle();
        pane.editor = Some(editor_state);
        Some(cancellation_handle)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
                    pane.shell = Some(BString::from(b"/bin/sh"));
                    pane.cwd = Some(BString::from(b"/"));
                });
            let mut blocked = SigSet::empty();
            blocked.add(Signal::SIGUSR1);
            let mut original = SigSet::empty();
            sigprocmask(SigmaskHow::SIG_BLOCK, Some(&blocked), Some(&mut original)).unwrap();
            let expected = SigSet::thread_get_mask().unwrap();
            let mut context = context_for(&fixture);
            context.flags = SPAWN_RESPAWN | SPAWN_KILL | SPAWN_EMPTY;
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
                        .winlinks
                        .first()
                        .unwrap();
                    SpawnContext {
                        session: registry
                            .winlink(winlink)
                            .unwrap()
                            .session_key(),
                        winlink: Some(winlink),
                        pane: Some(fixture.pane()),
                        index: -1,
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
            context.index = 1;
            context.flags = SPAWN_EMPTY | SPAWN_DETACHED;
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
                assert_eq!(window.name, b"window-\xff", "explicit window name changed");
                assert_eq!(pane.argv, [BString::from(b"command-\xfe\0stored")], "stored argv changed");
                assert_eq!(
                    pane.cwd
                        .as_ref()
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
                    pane.flags
                        .contains(crate::mux::window::PaneFlags::EMPTY),
                    "empty flag lost"
                );
                assert!(
                    !pane
                        .base()
                        .mode
                        .contains(ScreenMode::CURSOR),
                    "empty pane kept its cursor"
                );
                assert!(
                    pane.base()
                        .mode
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
            context.flags = SPAWN_EMPTY | SPAWN_RESPAWN | SPAWN_DETACHED;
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
                assert_eq!(window.panes, [pane_key], "respawn pane order changed");
                assert!(
                    pane.layout_cell()
                        .is_some(),
                    "respawn failed to restore the pane layout"
                );
                assert!(
                    pane.ictx
                        .is_some(),
                    "respawn failed to install its parser"
                );
                assert_eq!(pane.argv, [BString::from(b"command-\xfe\0stored")], "respawn replaced stored argv");
                assert_eq!(
                    pane.cwd
                        .as_ref()
                        .unwrap(),
                    b"/cwd-\xff",
                    "respawn replaced stored cwd"
                );
            });
            core.command_state()
                .discard_global_queue();
        }

        /// Given an occupied index, when creating without kill, then the original error and link remain.
        #[test]
        fn occupied_window_index_returns_the_original_error_without_mutation() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(0);
            let mut context = context_for(&fixture);
            context.index = 0;

            // When / Then
            assert_eq!(
                spawn_window(fixture.core(), &mut context, None, None),
                Err(BString::from(b"index 0 in use"))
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

        /// Given an invalid modal request or an existing modal pane, when spawning, then both guards
        /// return the original result before creating a pane or invoking an editor callback.
        #[test]
        fn modal_guards_reject_invalid_requests_before_side_effects() {
            // Given
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap();
            let _entered = runtime.enter();
            let fixture = PaneFixture::new(1);
            let core = fixture.core();
            let mut context = context_for(&fixture);
            context.flags = SPAWN_MODAL;

            // When / Then
            assert_eq!(
                spawn_pane(core, &mut context, None, None),
                Err(BString::from(b"modal pane must be floating"))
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
            context.flags |= SPAWN_FLOATING;
            assert_eq!(
                spawn_pane(core, &mut context, None, None),
                Err(BString::from(b"window already has a modal pane"))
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
                        .panes,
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
                pane.cwd
                    .as_ref()
                    .unwrap(),
                &pane.argv,
            );

            // Then
            assert_eq!(pane.argv[1], b"value\0suffix", "stored argv lost bytes");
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
        fn busy_target_errors_preserve_raw_session_names() {
            // Given / When / Then
            assert_eq!(
                cause_message(b"window ", b"session-\xff", b":3 still active").to_bytes(),
                b"window session-\xff:3 still active"
            );
            assert_eq!(
                cause_message(b"pane ", b"session-\xfe", b":3.0 close pending").to_bytes(),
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
            assert_eq!(pane.argv, [BString::from(b"printf"), BString::from(b"raw-\xff")]);
            assert!(
                context
                    .argv
                    .is_empty(),
                "argv ownership was not transferred"
            );
            assert_eq!(pane.cwd, Some(BString::from(b"/cwd-\xfe")));
        }

        /// Given stored respawn inputs, when no replacement is supplied, then argv and cwd remain intact.
        #[test]
        fn respawn_without_replacements_keeps_existing_inputs() {
            // Given
            let mut context = SpawnContext::default();
            let mut pane = Pane::empty();
            pane.argv = vec![BString::from(b"old-\xff")];
            pane.cwd = Some(BString::from(b"/old"));
            // When
            context.apply_command(&mut pane, None, None);
            // Then
            assert_eq!(pane.argv, [BString::from(b"old-\xff")]);
            assert_eq!(pane.cwd, Some(BString::from(b"/old")));
        }

        /// Given a default command with a NUL suffix, when applied, then only the C-visible prefix is stored.
        #[test]
        fn default_command_replaces_argv_at_the_nul_boundary() {
            // Given
            let mut context = SpawnContext::default();
            let mut pane = Pane::empty();
            pane.argv = vec![BString::from(b"old")];
            // When / Then
            context.apply_command(&mut pane, Some(BString::from(b"new-\xff\0ignored")), None);
            assert_eq!(pane.argv, [BString::from(b"new-\xff")]);
            context.apply_command(&mut pane, Some(BString::from(b"\0ignored")), None);
            assert!(
                pane.argv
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
            let core = crate::app::core::test_core();
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("_ref/tmp");
            std::fs::create_dir_all(&root).unwrap();
            let path = root.join(format!("mux-editor-{}.txt", std::process::id()));
            let expected = b"edited\0raw-\xff\n";
            std::fs::write(&path, expected).unwrap();
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_pane(Box::new(Pane::empty()))
                    .unwrap_or_else(|_| panic!("editor pane fixture"))
            });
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
                        core.with_registry(|registry| registry
                            .pane(key)
                            .unwrap()
                            .editor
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
                pane.editor = Some(editor);
                pane.status = 0;
                pane.flags
                    .insert(crate::mux::window::PaneFlags::STATUSREADY);
            });

            // When
            spawn_editor_finish(&core, key);
            spawn_editor_finish(&core, key);

            // Then
            assert_eq!(*received.borrow(), [expected.to_vec()], "completion bytes or count changed");
            assert!(!path.exists(), "editor temporary file survived completion");
        }

        /// Given an editor without a successful child status, when it finishes, then its callback gets
        /// an empty replacement without opening its nonexistent file.
        #[test]
        fn failed_editor_delivers_an_empty_replacement() {
            // Given
            let core = crate::app::core::test_core();
            let received = Rc::new(RefCell::new(None));
            let output = Rc::clone(&received);
            let mut pane = Box::new(Pane::empty());
            pane.editor = Some(Box::new(SpawnEditorState {
                path: Some(BString::from(b"/nonexistent/mux-editor")),
                pid: 42,
                callback: Rc::new(RefCell::new(Some(Box::new(move |_, bytes| {
                    *output.borrow_mut() = Some(bytes)
                })))),
            }));
            let key = core.with_registry_mut(|registry| {
                registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("editor pane fixture"))
            });

            // When
            spawn_editor_finish(&core, key);

            // Then
            assert_eq!(*received.borrow(), Some(Vec::new()), "failed editor did not complete empty");
        }
    }

    mod environment_composition {
        use super::*;

        /// Given an unattached client's raw PATH, when spawn inherits it, then it overrides the request
        /// environment, preserves bytes and maps a cleared client PATH to the existing literal value.
        #[test]
        fn unattached_client_path_overrides_request_and_preserves_cleared_semantics() {
            // Given
            let core = crate::app::core::test_core();
            let client = crate::control::test_support::queued_client(&core);
            let mut environment = Environment::default();
            environment.set(b"PATH", b"request", true);
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .environ
                    .set(b"PATH", b"/bin/\xff", true)
            });

            // When / Then
            environment.inherit_spawn_path(&core, Some(client));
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
            core.with_registry_mut(|registry| {
                registry
                    .client_mut(client)
                    .unwrap()
                    .environ
                    .clear(b"PATH")
            });
            environment.inherit_spawn_path(&core, Some(client));
            assert_eq!(
                environment
                    .find(b"PATH")
                    .unwrap()
                    .value(),
                Some(BString::from(b"(null)"))
            );
        }

        /// Given a missing client or PATH, when composing the spawn environment, then request PATH stays.
        #[test]
        fn absent_client_or_path_keeps_request_environment() {
            // Given
            let core = crate::app::core::test_core();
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
        assert!(PreparedArgv::from_words(&words).is_ok());
    }

    #[test]
    fn relative_cwd_keeps_empty_and_non_utf8_path_semantics() {
        assert_eq!(make_absolute_cwd(BString::default(), b"/base"), b"/base");
        assert_eq!(make_absolute_cwd(BString::from(b"cwd-\xff"), b"/base/"), b"/base//cwd-\xff");
    }

    #[test]
    fn local_spawn_flags_preserve_other_domains_placement_bits() {
        let placement_bit = 0x200;
        let flags = SpawnFlags::from_bits_retain(SPAWN_RESPAWN | placement_bit);
        assert!(flags.contains(SpawnFlags::RESPAWN));
        assert_eq!(flags.bits(), SPAWN_RESPAWN | placement_bit);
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
        assert_eq!(spawn_get_editor_pid(Some(&cancellation_handle)), 42);
    }
}
