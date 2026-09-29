pub use crate::app::server_client::Client;
use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char};
use std::os::fd::{FromRawFd, OwnedFd};
use std::rc::Rc;
use std::{mem, ptr};

use bstr::BString;

use crate::app::driver::IoContext;
use crate::app::server_client::{server_client_get_cwd, server_client_remove_pane};
use crate::app::server_fn::{server_redraw_window, server_redraw_window_borders, server_status_window};
use crate::command::arguments::{ArgValue, Args};
use crate::command::cmd::{CmdError, CmdFlow, CmdResult, argv_words, cmd_log_argv, cmd_stringify_words};
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_from_winlink_pane};
use crate::command::cmd_queue::QueueItemId;
use crate::config::options::{number as option_number, string as option_string};
use crate::environment::{Environment, environ_for_session};
use crate::format::format_single;
use crate::mux::layout::{layout_assign_pane, layout_close_pane, layout_floating_pane, layout_init};
use crate::mux::model::{LayoutNodeKey, ModelHandle, ModelRegistry, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::mux::names::default_window_name;
pub use crate::mux::session::Session;
use crate::mux::session::{session_add_ref, session_group_synchronize_from, session_remove_ref, session_select};
pub use crate::mux::window::LayoutGeometry;

pub use crate::mux::window::{Pane, WinLink, Window};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::pane::{PaneSpawnData, pane_child_exec};
use crate::process::{
    ChildArgv, ChildCString, ChildEnvp, ExecSignalState, PreparedArgv, PreparedEnvironment, PreparedShellArgv0,
    PwdMode,
};

use crate::app::server::server_clients;
use crate::control::control_reset_pane;
use crate::events::{Notification, NotificationData, events_fire};
use crate::mux::resize::default_window_size;

use crate::mux::window::{
    window_add_pane, window_add_ref, window_create, window_destroy_panes, window_pane_fd, window_pane_index,
    window_pane_reset_mode_all, window_pane_resize, window_pane_set_event, window_pop_zoom, window_push_zoom,
    window_redraw_active_switch, window_remove_pane, window_remove_ref, window_set_active_pane, winlink_add,
    winlink_find_by_index, winlink_remove, winlink_set_window, winlink_stack_remove,
};
use crate::ui::window_border::window_set_fill_cells;

use crate::app::log::LogBytes;
use crate::app::tmux::{checkshell, find_home};
use crate::platform::bytes::{build_c_string_or_fatal, c_string_bytes};
use crate::platform::compat::fdforkpty::{INT_MAX, fdforkpty};
use crate::platform::libc_bindings::{
    __errno_location, chdir, close, fclose, fdopen, fopen, fread, free, fseeko, ftello, fwrite, getcwd, malloc,
    mkstemp, sigfillset, sigprocmask, strerror, unlink,
};
pub use crate::platform::libc_bindings::{
    __off_t, SEEK_END, SEEK_SET, SIG_BLOCK, SIG_SETMASK, SIGHUP, SIZE_MAX, cc_t, sigset_t, winsize,
};
use crate::platform::xmalloc::xstrdup;
use crate::terminal::screen::ScreenMode;

type PendingEditorCallback = Box<dyn FnOnce(*mut c_char, usize)>;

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
}

impl Drop for SpawnEditorState {
    fn drop(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        let path = build_c_string_or_fatal(|value| value.bytes(path));
        // SAFETY: the owned C string remains live for this unlink call.
        unsafe {
            unlink(path.as_ptr());
        }
    }
}

#[derive(Default)]
pub struct SpawnContext {
    model: Option<ModelHandle>,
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

    fn lookup<K, T>(&self, key: Option<K>, find: impl FnOnce(&ModelRegistry, K) -> Option<&T>) -> *mut T {
        let (Some(model), Some(key)) = (self.model, key) else {
            return ptr::null_mut();
        };
        // SAFETY: spawn contexts are used on the server role thread while its driver owns the core; the
        // lookup does not re-enter the registry and the reference does not escape the closure.
        unsafe {
            model.with_registry(|registry| match find(registry, key) {
                Some(object) => ptr::from_ref(object).cast_mut(),
                None => ptr::null_mut(),
            })
        }
    }

    /// Returns the spawning session, or null once it is freed.
    pub fn session(&self) -> *mut Session {
        self.lookup(self.session, ModelRegistry::session)
    }

    /// Records the spawning session.
    pub fn set_session(&mut self, session: Option<&Session>) {
        self.session = None;
        if let Some(session) = session {
            self.session = session.key;
            self.model = session.model;
        }
    }

    /// Returns the spawning winlink, or null once it is freed.
    pub fn winlink(&self) -> *mut WinLink {
        self.lookup(self.winlink, ModelRegistry::winlink)
    }

    /// Records the spawning winlink.
    pub fn set_winlink(&mut self, winlink: Option<&WinLink>) {
        self.winlink = None;
        if let Some(winlink) = winlink {
            self.winlink = winlink.key;
            self.model = Some(winlink.model);
        }
    }

    /// Returns the pane used for respawn or placement, or null once it is freed.
    pub fn pane(&self) -> *mut Pane {
        self.lookup(self.pane, ModelRegistry::pane)
    }

    /// Records the pane used for respawn or placement.
    pub fn set_pane(&mut self, pane: Option<&Pane>) {
        self.pane = None;
        if let Some(pane) = pane {
            self.pane = pane.key;
            self.model = pane.model;
        }
    }
}
pub use crate::platform::libc_bindings::{_PATH_BSHELL, _PATH_DEFPATH, _PATH_TMP};
pub const WINDOW_ZOOMED: i32 = 0x8;
pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1;

pub const SPAWN_KILL: i32 = 0x1;
pub const SPAWN_DETACHED: i32 = 0x2;
pub const SPAWN_RESPAWN: i32 = 0x4;
pub const SPAWN_NONOTIFY: i32 = 0x10;
pub const SPAWN_EMPTY: i32 = 0x40;
pub const SPAWN_ZOOM: i32 = 0x80;
pub const SPAWN_FLOATING: i32 = 0x100;
pub const SPAWN_MODAL: i32 = 0x800;
pub const SPAWN_FLOATOVERZOOM: i32 = 0x1000;

macro_rules! c_string_slice {
    ($value:expr) => {
        CStr::from_ptr($value).to_bytes()
    };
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

pub(crate) enum RespawnTarget {
    Pane,
    Window,
}

struct RespawnModelPins {
    model: ModelHandle,
    session: SessionKey,
    window: WindowKey,
}

impl Drop for RespawnModelPins {
    fn drop(&mut self) {
        unsafe {
            let window = self
                .model
                .with_registry(|registry| {
                    registry
                        .window_mut(self.window)
                        .map(|w| w as *mut Window)
                });
            if let Some(window) = window {
                window_remove_ref(window, c"respawn request".as_ptr());
            }
            let session = self
                .model
                .with_registry(|registry| {
                    registry
                        .session_mut(self.session)
                        .map(|s| s as *mut Session)
                });
            if let Some(session) = session {
                session_remove_ref(session, c"respawn request".as_ptr());
            }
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
    flags: i32,
}

unsafe fn respawn_snapshot_cwd(
    core: ModelHandle,
    item: QueueItemId,
    requested_cwd: Option<&[u8]>,
) -> Option<BString> {
    let requested_cwd = requested_cwd?;

    let client = core
        .state()
        .queue_item(item)
        .client();
    let target_session = core
        .state()
        .queue_item(item)
        .target()
        .session();
    let mut cwd =
        format_single(core, item, requested_cwd, client, target_session, ptr::null_mut(), ptr::null_mut());
    if cwd.starts_with(b"/") {
        return Some(cwd);
    }
    let base = server_client_get_cwd(client, target_session);
    Some(make_absolute_cwd(cwd, &base))
}

unsafe fn respawn_snapshot_client_path(core: ModelHandle, environment: &mut Environment, item: QueueItemId) {
    let client = core
        .state()
        .queue_item(item)
        .client();
    if client.is_null()
        || !(*client)
            .session()
            .is_null()
    {
        return;
    }
    let Some(entry) = (*client)
        .environ
        .find(b"PATH")
    else {
        return;
    };
    let value = match entry.value() {
        Some(value) => value,
        None => BString::from(b"(null)"),
    };
    environment.set(b"PATH", value, false);
}

fn cause_message(prefix: &[u8], name: &[u8], suffix: &[u8]) -> CString {
    build_c_string_or_fatal(|out| {
        out.bytes(prefix);
        out.bytes(name);
        out.bytes(suffix);
    })
}

pub(crate) unsafe fn prepare_respawn_request(
    item: QueueItemId,
    mut context: SpawnContext,
    target: RespawnTarget,
) -> Result<OwnedRespawnRequest, *mut c_char> {
    // Preparing the request pins the session and window; the link itself is only read.
    let session = context.session();
    let winlink = context.winlink();
    let target_pane = context.pane();
    let flags = context.flags;
    let winlink = &*winlink;
    let window = winlink.window();
    let pane = match target {
        RespawnTarget::Pane => {
            let pane = target_pane;
            if window_pane_fd(pane).is_some() && flags & SPAWN_KILL == 0 {
                let mut index = 0;
                window_pane_index(pane, &raw mut index);
                let suffix = format!(":{}.{} still active", winlink.idx, index);
                let cause = xstrdup(cause_message(b"pane ", &(*session).name, suffix.as_bytes()).as_ptr());
                return Err(cause);
            }
            Some(
                (*pane)
                    .key
                    .expect("registered respawn pane must have a key"),
            )
        }
        RespawnTarget::Window => {
            if flags & SPAWN_KILL == 0 {
                let mut pane = crate::mux::window::window_pane_first(window);
                while !pane.is_null() {
                    if window_pane_fd(pane).is_some() {
                        let suffix = format!(":{} still active", winlink.idx);
                        let cause =
                            xstrdup(cause_message(b"window ", &(*session).name, suffix.as_bytes()).as_ptr());
                        return Err(cause);
                    }
                    pane = crate::mux::window::window_pane_next(window, pane);
                }
            }
            None
        }
    };

    let model = (*window).model();
    let requested_cwd = context
        .cwd
        .as_ref()
        .map(|cwd| cwd.as_slice());
    let cwd = respawn_snapshot_cwd(model, item, requested_cwd);
    respawn_snapshot_client_path(model, &mut context.environment, item);
    let session_key = (*session)
        .key
        .expect("registered respawn session must have a key");
    let window_key = (*window)
        .key
        .expect("registered respawn window must have a key");
    session_add_ref(session, c"respawn request".as_ptr());
    window_add_ref(window, c"respawn request".as_ptr());

    let request = OwnedRespawnRequest {
        item,
        pins: RespawnModelPins {
            model,
            session: session_key,
            window: window_key,
        },
        session: session_key,
        window: window_key,
        pane,
        window_index: winlink.idx,
        argv: context.argv,
        environment: context.environment,
        cwd,
        flags,
    };
    Ok(request)
}

unsafe fn respawn_target_pointers(
    request: &OwnedRespawnRequest,
) -> Option<(*mut Session, *mut WinLink, *mut Pane)> {
    let model = request
        .pins
        .model;
    let (session, window, pane) = model.with_registry(|registry| {
        let session = registry.session_mut(request.session)? as *mut Session;
        let window = registry.window_mut(request.window)? as *mut Window;
        let pane = match request.pane {
            Some(key) => registry.pane_mut(key)? as *mut Pane,
            None => ptr::null_mut(),
        };
        Some((session, window, pane))
    })?;
    let winlink = winlink_find_by_index(&raw mut (*session).windows, request.window_index);
    let link = winlink.as_ref()?;
    if link.window_key != Some(request.window) || link.window() != window {
        return None;
    }
    Some((session, winlink, pane))
}

unsafe fn run_respawn_request(request: &mut OwnedRespawnRequest) -> CmdResult {
    let mut retval = Err(CmdError);
    let mut cause = ptr::null_mut();

    if let Some((session, winlink, pane)) = respawn_target_pointers(&request) {
        let mut context = SpawnContext::default();
        context.set_session(session.as_ref());
        context.set_winlink(winlink.as_ref());
        context.set_pane(pane.as_ref());
        context.argv = mem::take(&mut request.argv);
        context.environment = mem::take(&mut request.environment);
        context.index = -1;
        context.cwd = request
            .cwd
            .take();
        context.flags = request.flags;
        let succeeded = if request
            .pane
            .is_some()
        {
            let spawned = spawn_pane(&raw mut context, &raw mut cause, Some(request.item), ptr::null_mut());
            if let Some(pane) = spawned.as_mut() {
                pane.flags
                    .insert(crate::mux::window::PaneFlags::REDRAW);
                let window = pane.window();
                server_redraw_window_borders(window);
                server_status_window(window);
                true
            } else {
                false
            }
        } else {
            let spawned = spawn_window(&raw mut context, &raw mut cause, Some(request.item), ptr::null_mut());
            if let Some(winlink) = spawned.as_ref() {
                server_redraw_window(winlink.window());
                true
            } else {
                false
            }
        };
        if succeeded {
            retval = Ok(CmdFlow::Normal);
        }
    } else {
        cause = xstrdup(c"target no longer exists".as_ptr());
    }

    if retval.is_err() {
        let respawning_pane = request
            .pane
            .is_some();
        request
            .pins
            .model
            .state()
            .queue_item(request.item)
            .error_fmt(|message| {
                message.bytes(if respawning_pane {
                    b"respawn pane failed: ".as_slice()
                } else {
                    b"respawn window failed: ".as_slice()
                });
                message.bytes(c_string_slice!(cause));
            });
    }
    free(cause.cast());
    retval
}

pub(crate) unsafe fn commit_respawn_request_now(mut request: OwnedRespawnRequest) -> CmdResult {
    if !request
        .pins
        .model
        .state()
        .queue_item(request.item)
        .is_current()
    {
        return Ok(CmdFlow::Normal);
    }
    let retval = run_respawn_request(&mut request);
    drop(request);
    retval
}

pub(crate) unsafe fn commit_respawn_request(mut request: OwnedRespawnRequest, io: &mut IoContext<'_>) -> bool {
    let item = request.item;
    if !io
        .core()
        .queue_item(item)
        .is_current()
    {
        return false;
    }
    let retval = run_respawn_request(&mut request);
    drop(request);
    io.core_handle()
        .state()
        .complete_pending(item, retval, io)
}

pub(crate) unsafe fn cancel_respawn_request(request: OwnedRespawnRequest, io: &mut IoContext<'_>) -> bool {
    let item = request.item;
    if !io
        .core()
        .queue_item(item)
        .is_current()
    {
        return false;
    }
    let respawning_pane = request
        .pane
        .is_some();
    io.core()
        .queue_item(item)
        .error_fmt(|message| {
            message.bytes(if respawning_pane {
                b"respawn pane failed: target no longer exists".as_slice()
            } else {
                b"respawn window failed: target no longer exists".as_slice()
            });
        });
    drop(request);
    io.core_handle()
        .state()
        .complete_pending(item, Err(CmdError), io)
}

unsafe fn spawn_log(from: &str, context: &SpawnContext) {
    let session = context.session();
    let winlink = context.winlink();
    let pane = context.pane();
    let name: &[u8] = match &context.name {
        Some(name) => name,
        None => b"none",
    };
    crate::log_debug!("{from}: name={}, flags={:#x}", LogBytes::new(name), context.flags);

    let session_id = (*session)
        .id
        .get();
    match (winlink.as_ref(), pane.as_ref()) {
        (Some(winlink), Some(pane)) => crate::log_debug!(
            "{from}: s=${session_id} wl={} wp0=%{} idx={}",
            winlink.idx,
            pane.id
                .get(),
            context.index
        ),
        (Some(winlink), None) => {
            crate::log_debug!("{from}: s=${session_id} wl={} wp0=none idx={}", winlink.idx, context.index)
        }
        (None, Some(pane)) => {
            crate::log_debug!(
                "{from}: s=${session_id} wl=none wp0=%{} idx={}",
                pane.id
                    .get(),
                context.index
            )
        }
        (None, None) => crate::log_debug!("{from}: s=${session_id} wl=none wp0=none idx={}", context.index),
    }
}
unsafe fn spawn_fire_pane_created(context: &SpawnContext, pane_pointer: *mut Pane) {
    let mut target = FindState::default();
    let pane = &mut *pane_pointer;
    let session = context.session();
    let winlink_pointer = context.winlink();
    let mut payload_pointer = NotificationData::new();
    cmd_find_from_winlink_pane(&mut target, winlink_pointer, pane_pointer, FindFlags::empty());
    payload_pointer.set_target(&target);
    // SAFETY: the payload is newly created and remains exclusively owned until events_fire consumes it.
    let payload = &mut *payload_pointer;
    payload.set_session(b"session", &*session);
    payload.set_window(b"window", &*pane.window());
    let winlink = &*winlink_pointer;
    payload.set_int(b"window_index", winlink.idx);
    payload.set_pane(b"pane", pane);
    let command = cmd_stringify_words(
        pane.argv
            .iter()
            .map(|argument| argument.as_slice()),
    );
    if !command.is_empty() {
        payload.set(b"pane_command", command.as_slice());
    } else if let Some(shell) = pane
        .shell
        .as_ref()
    {
        payload.set(b"pane_command", shell.as_slice());
    }
    if let Some(cwd) = pane
        .cwd
        .as_ref()
    {
        payload.set(b"pane_current_path", cwd.as_slice());
    }
    payload.set_int(b"created_empty", (context.flags & SPAWN_EMPTY != 0) as i32);
    payload.set_int(b"created_respawn", (context.flags & SPAWN_RESPAWN != 0) as i32);
    events_fire(Notification::PaneCreated(payload_pointer));
}
pub unsafe fn spawn_window(
    mut sc: *mut SpawnContext,
    mut cause: *mut *mut ::core::ffi::c_char,
    item: Option<QueueItemId>,
    client: *mut Client,
) -> *mut WinLink {
    let context = &*sc;
    let mut s: *mut Session = context.session();
    let mut w: *mut Window = ptr::null_mut();
    let mut wp: *mut Pane = ptr::null_mut();
    let mut wl: *mut WinLink = context.winlink();
    let mut index: i32 = context.index;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut xpixel: u32 = 0;
    let mut ypixel: u32 = 0;
    let core = (*s)
        .model()
        .state();
    let session_owner = (*s).option_owner();
    spawn_log("spawn_window", context);
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        let winlink = &*wl;
        w = winlink.window();
        let window_index = winlink.idx;
        if !(*sc).flags & SPAWN_KILL != 0 {
            wp = crate::mux::window::window_pane_first(w);
            while !wp.is_null() {
                if window_pane_fd(wp).is_some() {
                    break;
                }
                wp = crate::mux::window::window_pane_next(w, wp);
            }
            if !wp.is_null() {
                let suffix = format!(":{window_index} still active");
                *cause = xstrdup(cause_message(b"window ", &(*s).name, suffix.as_bytes()).as_ptr());
                return ptr::null_mut();
            }
        }
        wp = crate::mux::window::window_pane_first(w);
        while !wp.is_null() {
            if !(*wp)
                .endpoint
                .get()
                .is_null()
                || !(*wp)
                    .pipe_endpoint
                    .get()
                    .is_null()
            {
                let suffix = format!(":{window_index} close pending");
                *cause = xstrdup(cause_message(b"window ", &(*s).name, suffix.as_bytes()).as_ptr());
                return ptr::null_mut();
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        let retained_pane_pointer = crate::mux::window::window_pane_first(w);
        let context = &mut *sc;
        context.set_pane(retained_pane_pointer.as_ref());
        let retained_pane = &*retained_pane_pointer;
        let retained_key = retained_pane.model_key();
        {
            let window = &mut *w;
            window
                .panes
                .remove(0);
        }
        (&mut *w).clear_layout(false);
        window_destroy_panes(w);
        let window = &mut *w;
        window
            .panes
            .insert(0, retained_key);
        let (width, height) = (window.sx, window.sy);
        window_pane_resize(retained_pane_pointer, width, height);
        layout_init(&mut *w, &mut *retained_pane_pointer);
        let window = &mut *w;
        window.set_active(None);
        window_set_active_pane(w, retained_pane_pointer, 0 as i32);
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 && index != -1 as i32 {
        wl = winlink_find_by_index(&raw mut (*s).windows, index);
        if !wl.is_null() && !(*sc).flags & SPAWN_KILL != 0 {
            *cause = xstrdup(build_c_string_or_fatal(|out| write!(out, "index {index} in use")).as_ptr());
            return ptr::null_mut();
        }
        if !wl.is_null() {
            (*wl).flags &= !WINLINK_ALERTFLAGS;
            events_fire(Notification::WindowUnlinked(NotificationData::for_winlink(&mut *wl)));
            winlink_stack_remove(&raw mut (*s).lastw, wl);
            winlink_remove(&raw mut (*s).windows, wl);
            let session = &mut *s;
            if session.current() == wl {
                session.assign_current(None);
                (*sc).flags &= !SPAWN_DETACHED;
            }
        }
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        if index == -1 as i32 {
            index = (-1 - option_number(core, session_owner, b"base-index")) as i32;
        }
        wl = winlink_add(&raw mut (*s).windows, index);
        let context = &mut *sc;
        context.set_winlink(wl.as_ref());
        if wl.is_null() {
            *cause = xstrdup(build_c_string_or_fatal(|out| write!(out, "couldn't add window {index}")).as_ptr());
            return ptr::null_mut();
        }
        default_window_size(
            client,
            s,
            ptr::null_mut(),
            &raw mut sx,
            &raw mut sy,
            &raw mut xpixel,
            &raw mut ypixel,
            -1 as i32,
        );
        w = window_create((*s).model(), sx, sy, xpixel, ypixel);
        if w.is_null() {
            winlink_remove(&raw mut (*s).windows, wl);
            *cause =
                xstrdup(build_c_string_or_fatal(|out| write!(out, "couldn't create window {index}")).as_ptr());
            return ptr::null_mut();
        }
        let session = &mut *s;
        if session
            .current()
            .is_null()
        {
            session.assign_current(wl.as_ref());
        }
        let winlink = &mut *wl;
        winlink.set_session(session);
        (*w).latest = match client.as_ref() {
            Some(client) => client.model_key,
            None => None,
        };
        winlink_set_window(wl, w);
    } else {
        w = ptr::null_mut();
    }
    (*sc).flags |= SPAWN_NONOTIFY;
    wp = spawn_pane(sc, cause, item, client);
    if wp.is_null() {
        if !(*sc).flags & SPAWN_RESPAWN != 0 {
            winlink_remove(&raw mut (*s).windows, wl);
        }
        return ptr::null_mut();
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        if let Some(name) = &(*sc).name {
            (*w).name = name.clone();
            (&mut *(*w).options()).set_number(b"automatic-rename", 0);
        } else {
            // SAFETY: `w` is the live window and no mutation occurs during read-only naming.
            (*w).name = default_window_name(&*w);
        }
        window_set_fill_cells(w);
    }
    if !(*sc).flags & SPAWN_DETACHED != 0 {
        let winlink = &*wl;
        session_select(s, winlink.idx);
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        events_fire(Notification::WindowCreated(NotificationData::for_window(&mut *w)));
        events_fire(Notification::WindowLinked(NotificationData::for_winlink(&mut *wl)));
    }
    session_group_synchronize_from(s);
    return wl;
}

pub unsafe fn spawn_pane(
    mut sc: *mut SpawnContext,
    mut cause: *mut *mut ::core::ffi::c_char,
    item: Option<QueueItemId>,
    client: *mut Client,
) -> *mut Pane {
    let mut c = client;
    let context = &*sc;
    let mut s: *mut Session = context.session();
    let mut ts: *mut Session = ptr::null_mut();
    let winlink_pointer = context.winlink();
    let winlink = &*winlink_pointer;
    let mut w: *mut Window = winlink.window();
    let mut new_wp: *mut Pane = ptr::null_mut();
    let mut cwd: Option<BString> = None;
    let mut path: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut actual_cwd: *const ::core::ffi::c_char = ptr::null();
    let mut idx: u32 = 0;
    let mut hlimit: u32 = 0;
    let mut ws: winsize = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let mut set: sigset_t = sigset_t {
        __val: [0; 16],
    };
    let mut oldset: sigset_t = sigset_t {
        __val: [0; 16],
    };
    let core = (*s)
        .model()
        .state();
    let session_owner = (*s).option_owner();
    if let Some(item) = item {
        let queue_item = core.queue_item(item);
        ts = queue_item
            .target()
            .session();
        c = queue_item.client();
    } else {
        ts = s;
    }
    spawn_log("spawn_pane", context);
    if (*sc).flags & SPAWN_MODAL != 0 {
        if !(*sc).flags & SPAWN_FLOATING != 0 {
            *cause = xstrdup(build_c_string_or_fatal(|out| out.bytes(b"modal pane must be floating")).as_ptr());
            return ptr::null_mut();
        }
        let window = &*w;
        if !window
            .modal()
            .is_null()
        {
            *cause =
                xstrdup(build_c_string_or_fatal(|out| out.bytes(b"window already has a modal pane")).as_ptr());
            return ptr::null_mut();
        }
    }
    if let Some(cwd_format) = context
        .cwd
        .as_ref()
    {
        let mut requested_cwd = if item.is_some() {
            format_single((*w).model(), item, cwd_format, c, ts, ptr::null_mut(), ptr::null_mut())
        } else {
            cwd_format.clone()
        };
        if !requested_cwd.starts_with(b"/") {
            let base = server_client_get_cwd(c, ts);
            requested_cwd = make_absolute_cwd(requested_cwd, &base);
        }
        cwd = Some(requested_cwd);
    } else if !(*sc).flags & SPAWN_RESPAWN != 0 {
        cwd = Some(server_client_get_cwd(c, ts));
    }
    hlimit = option_number(core, session_owner, b"history-limit") as u32;
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        let pane_pointer = context.pane();
        if window_pane_fd(pane_pointer).is_some() && !(*sc).flags & SPAWN_KILL != 0 {
            window_pane_index(pane_pointer, &raw mut idx);
            let suffix = format!(":{}.{} still active", winlink.idx, idx);
            *cause = xstrdup(cause_message(b"pane ", &(*s).name, suffix.as_bytes()).as_ptr());
            return ptr::null_mut();
        }
        let pane = &mut *pane_pointer;
        if !pane
            .endpoint
            .get()
            .is_null()
            || !pane
                .pipe_endpoint
                .get()
                .is_null()
        {
            let suffix = format!(":{}.{} close pending", winlink.idx, idx);
            *cause = xstrdup(cause_message(b"pane ", &(*s).name, suffix.as_bytes()).as_ptr());
            return ptr::null_mut();
        }
        window_pane_reset_mode_all(pane_pointer);
        let pane = &mut *pane_pointer;
        pane.base
            .reinit(false);
        drop(
            pane.ictx
                .take(),
        );
        pane.offset
            .used = 0 as usize;
        pane.base_offset = 0 as usize;
        pane.pipe_offset
            .used = 0 as usize;
        for r#loop in server_clients!(snapshot) {
            if (*r#loop)
                .flags
                .intersects(crate::app::server_client::ClientFlags::CONTROL)
            {
                control_reset_pane(r#loop, pane_pointer);
            }
        }
        new_wp = pane_pointer;
        (*new_wp)
            .flags
            .remove(crate::mux::window::PaneFlags::STATUSREADY | crate::mux::window::PaneFlags::STATUSDRAWN);
    } else {
        if (*sc)
            .layout_cell
            .is_none()
        {
            new_wp = window_add_pane(w, ptr::null_mut(), hlimit, (*sc).flags);
            layout_init(&mut *w, &mut *new_wp);
        } else {
            new_wp = window_add_pane(w, context.pane(), hlimit, (*sc).flags);
            if (*sc).flags & SPAWN_ZOOM != 0 {
                layout_assign_pane(
                    &mut *w,
                    (*sc)
                        .layout_cell
                        .expect("layout cell key"),
                    &mut *new_wp,
                    true,
                );
            } else {
                layout_assign_pane(
                    &mut *w,
                    (*sc)
                        .layout_cell
                        .expect("layout cell key"),
                    &mut *new_wp,
                    false,
                );
            }
        }
        if (*sc).flags & SPAWN_FLOATING != 0 {
            let cell = (*new_wp)
                .layout_cell()
                .expect("pane must have a layout cell");
            (*w).layout
                .set_floating(cell, true);
        }
        if (*sc).flags & SPAWN_FLOATOVERZOOM != 0 {
            (*new_wp)
                .flags
                .insert(crate::mux::window::PaneFlags::FLOATOVERZOOM);
        }
        if (*w).flags & WINDOW_ZOOMED != 0 {
            let pane = &mut *new_wp;
            pane.set_saved_layout_cell(pane.layout_cell());
        }
    }
    if context
        .argv
        .is_empty()
        && !(*sc).flags & SPAWN_RESPAWN != 0
    {
        let command = option_string(core, session_owner, b"default-command");
        if command.is_empty() {
            (*new_wp)
                .argv
                .clear();
        } else {
            (*new_wp).argv = vec![BString::from(c_string_bytes(command.as_slice()))];
        }
    } else if !context
        .argv
        .is_empty()
    {
        (*new_wp).argv = mem::take(&mut (*sc).argv);
    }
    if let Some(cwd) = cwd {
        (*new_wp).cwd = Some(BString::from(c_string_bytes(cwd.as_slice())));
    }
    let mut child = environ_for_session(s, true);
    let child_environment = &mut child;
    child_environment.copy_from(&context.environment);
    let pane_id = (*new_wp)
        .id
        .get();
    child_environment.set(b"TMUX_PANE", format!("%{pane_id}"), false);
    if !c.is_null()
        && (*c)
            .session()
            .is_null()
    {
        if let Some(entry) = (*c)
            .environ
            .find(b"PATH")
        {
            let value = match entry.value() {
                Some(value) => value,
                None => BString::from(b"(null)"),
            };
            child_environment.set(b"PATH", value, false);
        }
    }
    if child_environment
        .find(b"PATH")
        .is_none()
    {
        child_environment.set(b"PATH", c_string_slice!(_PATH_DEFPATH.as_ptr()), false);
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        let mut shell = option_string(core, session_owner, b"default-shell");
        if !checkshell(&shell) {
            shell = BString::from(c_string_slice!(_PATH_BSHELL.as_ptr()));
        }
        (*new_wp).shell = Some(BString::from(c_string_bytes(shell.as_slice())));
    }
    let shell_bytes = (*new_wp)
        .shell
        .as_ref()
        .expect("spawned pane has a shell");
    let cwd_bytes = (*new_wp)
        .cwd
        .as_ref()
        .expect("spawned pane has a cwd");
    child_environment.set(b"SHELL", shell_bytes.as_slice(), false);
    crate::log_debug!("spawn_pane: shell={}", LogBytes::new(shell_bytes.as_slice()));
    let shell_storage = build_c_string_or_fatal(|value| value.bytes(shell_bytes));
    let shell = shell_storage.as_ptr();
    let cwd_storage = build_c_string_or_fatal(|value| value.bytes(cwd_bytes));
    let cwd = cwd_storage.as_ptr();
    let pane_argv_storage: Vec<CString> = (*new_wp)
        .argv
        .iter()
        .map(|argument| build_c_string_or_fatal(|value| value.bytes(argument)))
        .collect();
    let mut pane_argv: Vec<_> = pane_argv_storage
        .iter()
        .map(|argument| {
            argument
                .as_ptr()
                .cast_mut()
        })
        .collect();
    let command = cmd_stringify_words(
        (*new_wp)
            .argv
            .iter()
            .map(|argument| argument.as_slice()),
    );
    if !command.is_empty() {
        crate::log_debug!("spawn_pane: cmd={}", LogBytes::new(command.as_slice()));
    }
    crate::log_debug!("spawn_pane: cwd={}", LogBytes::new(c_string_slice!(cwd)));
    cmd_log_argv(&argv_words(pane_argv.len() as i32, pane_argv.as_mut_ptr()), c"spawn_pane");
    child.log_variables("spawn_pane: environment ");
    let pane = &*new_wp;
    let grid = pane
        .base
        .grid();
    ws.ws_col = grid.width as u16;
    ws.ws_row = grid.height as u16;
    // winsize stores only the low 16 bits of the product.
    ws.ws_xpixel = ((*w).xpixel as u16).wrapping_mul(ws.ws_col);
    ws.ws_ypixel = ((*w).ypixel as u16).wrapping_mul(ws.ws_row);
    sigfillset(&raw mut set);
    sigprocmask(SIG_BLOCK, &raw mut set, &raw mut oldset);
    let mut pane_fd = -1;
    if (*sc).flags & SPAWN_EMPTY != 0 {
        (*new_wp)
            .flags
            .insert(crate::mux::window::PaneFlags::EMPTY);
        (*new_wp)
            .base
            .mode
            .remove(ScreenMode::CURSOR);
        (*new_wp)
            .base
            .mode
            .insert(ScreenMode::CRLF);
    } else {
        (*new_wp)
            .flags
            .remove(crate::mux::window::PaneFlags::EMPTY);
        let prepared_environment = PreparedEnvironment::prepare(&child).ok();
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
                .unwrap_or_else(|| ChildCString::failed(Some(shell_storage.as_c_str())))
        } else {
            ChildCString::borrowed(None)
        };
        let command = if pane_argv.len() == 1 {
            pane_argv[0]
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
            command,
        ];
        let prepared_argv = if pane_argv.is_empty() {
            PreparedArgv::prepare(1, shell_argv.as_mut_ptr()).ok()
        } else if pane_argv.len() == 1 {
            PreparedArgv::prepare(shell_argv.len() as i32, shell_argv.as_mut_ptr()).ok()
        } else {
            PreparedArgv::prepare(pane_argv.len() as i32, pane_argv.as_mut_ptr()).ok()
        };
        let argv_view = prepared_argv
            .as_ref()
            .map(PreparedArgv::child_view)
            .unwrap_or_else(ChildArgv::failed);
        let session_cc = (*s)
            .tio
            .as_ref()
            .map(|termios| termios.c_cc);
        let core = context
            .model
            .expect("spawn context missing core handle");
        let key = core
            .state()
            .options(crate::config::options::OptionOwner::Global)
            .number(b"backspace") as u64;
        let backspace = if key >= 0x7f { 0x7f as cc_t } else { key as cc_t };
        let signal_state = ExecSignalState::prepare(oldset);
        let home = match find_home() {
            Some(home) => Some(build_c_string_or_fatal(|value| value.bytes(&home))),
            None => None,
        };
        let home_pointer = match home.as_ref() {
            Some(home) => home.as_ptr(),
            None => ptr::null(),
        };
        if !getcwd(&raw mut path as *mut ::core::ffi::c_char, size_of::<[::core::ffi::c_char; 4096]>()).is_null()
        {
            if chdir(cwd) == 0 as i32 {
                actual_cwd = cwd;
            } else if !home_pointer.is_null() && chdir(home_pointer) == 0 as i32 {
                actual_cwd = home_pointer;
            } else if chdir(b"/\0".as_ptr() as *const ::core::ffi::c_char) == 0 as i32 {
                actual_cwd = b"/\0".as_ptr() as *const ::core::ffi::c_char;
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
            Some(CStr::from_ptr(shell))
        } else {
            argv_view
                .first()
                .map(|program| CStr::from_ptr(program))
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
        (*new_wp).pid =
            fdforkpty(INT_MAX, &raw mut pane_fd, tty_name.as_mut_ptr(), ptr::null_mut(), &raw mut ws);
        if (*new_wp).pid == -1 as i32 {
            let spawn_error = *__errno_location();
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PANE,
                -1,
                spawn_error,
            ));
            *cause = xstrdup(
                build_c_string_or_fatal(|out| {
                    out.bytes(b"fork failed: ");
                    out.c_str(strerror(spawn_error));
                })
                .as_ptr(),
            );
            if !(*sc).flags & SPAWN_RESPAWN != 0 {
                server_client_remove_pane(new_wp);
                layout_close_pane(new_wp);
                window_remove_pane(w, new_wp);
            }
            sigprocmask(SIG_SETMASK, &raw mut oldset, ptr::null_mut());
            return ptr::null_mut();
        }
        if (*new_wp).pid != 0 as i32 {
            (*new_wp).tty = BString::from(CStr::from_ptr(tty_name.as_ptr()).to_bytes());
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PANE,
                (*new_wp).pid,
                0,
            ));
            if !actual_cwd.is_null()
                && chdir(&raw mut path as *mut ::core::ffi::c_char) != 0 as i32
                && (home_pointer.is_null() || chdir(home_pointer) != 0 as i32)
            {
                chdir(b"/\0".as_ptr() as *const ::core::ffi::c_char);
            }
        } else {
            pane_child_exec(&pane_spawn_data);
        }
    }
    (*new_wp)
        .flags
        .remove(crate::mux::window::PaneFlags::EXITED);
    sigprocmask(SIG_SETMASK, &raw mut oldset, ptr::null_mut());
    let descriptor = if pane_fd == -1 {
        None
    } else {
        Some(OwnedFd::from_raw_fd(pane_fd))
    };
    window_pane_set_event(new_wp, descriptor);
    spawn_fire_pane_created(&*sc, new_wp);
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        return new_wp;
    }
    if (*sc).flags & SPAWN_MODAL != 0 {
        let window = &mut *w;
        let active = window.active();
        window.set_modal_last(active.as_ref());
        window.set_modal(new_wp.as_ref());
        window_redraw_active_switch(w, new_wp);
        if (*sc).flags & SPAWN_NONOTIFY != 0 {
            window_set_active_pane(w, new_wp, 0 as i32);
        } else {
            window_set_active_pane(w, new_wp, 1 as i32);
        }
    } else {
        let window = &*w;
        let should_select = (!(*sc).flags & SPAWN_DETACHED != 0
            || window
                .active()
                .is_null())
            && window
                .modal()
                .is_null();
        if should_select {
            if (*sc).flags & SPAWN_NONOTIFY != 0 {
                window_set_active_pane(w, new_wp, 0 as i32);
            } else {
                window_set_active_pane(w, new_wp, 1 as i32);
            }
        }
    }
    if !(*sc).flags & SPAWN_NONOTIFY != 0 {
        events_fire(Notification::WindowLayoutChanged(NotificationData::for_window(&mut *w)));
    }
    return new_wp;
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
pub unsafe fn spawn_editor_finish(pane: &mut Pane) {
    let Some(editor_state) = pane
        .editor
        .take()
    else {
        return;
    };
    let mut buffer: *mut c_char = ptr::null_mut();
    let mut length = 0_i64;
    let mut status = 128 + SIGHUP;
    if pane
        .flags
        .contains(crate::mux::window::PaneFlags::STATUSREADY)
    {
        if pane.status & 0x7f == 0 {
            status = (pane.status & 0xff00) >> 8;
        } else if ((pane.status & 0x7f) + 1) as i8 as i32 >> 1 > 0 {
            status = (pane.status & 0x7f) + 128;
        }
    }
    let Some(callback) = editor_state.take_callback() else {
        return;
    };
    if status != 0 {
        callback(ptr::null_mut(), 0);
        return;
    }
    let path = editor_state
        .path
        .as_ref()
        .expect("the pane owns the editor path");
    let path = build_c_string_or_fatal(|value| value.bytes(path));
    let file = fopen(path.as_ptr(), c"r".as_ptr());
    if !file.is_null() {
        if fseeko(file, 0 as __off_t, SEEK_END) == 0 {
            length = ftello(file) as i64;
            if length > 0 && length as u64 <= SIZE_MAX as u64 {
                if fseeko(file, 0 as __off_t, SEEK_SET) == 0 {
                    buffer = malloc(length as usize).cast();
                    if !buffer.is_null() && fread(buffer.cast(), length as usize, 1, file) != 1 {
                        free(buffer.cast());
                        buffer = ptr::null_mut();
                        length = 0;
                    }
                }
            } else {
                length = 0;
            }
        }
        fclose(file);
    }
    callback(buffer, length as usize);
}
pub unsafe fn spawn_editor(
    client: *mut Client,
    buffer: &[u8],
    callback: Box<dyn FnOnce(*mut c_char, usize)>,
) -> Option<Box<SpawnEditorState>> {
    let mut context = SpawnContext::default();
    let session_pointer = (*client).session();
    let session = &*session_pointer;
    let winlink_pointer = session.current();
    let winlink = &*winlink_pointer;
    let window_pointer = winlink.window();
    let window = &*window_pointer;
    let mut cause: *mut c_char = ptr::null_mut();
    let mut path: [::core::ffi::c_char; 19] =
        mem::transmute::<[u8; 19], [::core::ffi::c_char; 19]>(*b"/tmp/tmux.XXXXXXXX\0");
    if !window
        .modal()
        .is_null()
    {
        return None;
    }
    let descriptor = mkstemp(path.as_mut_ptr());
    if descriptor == -1 {
        return None;
    }
    let file = fdopen(descriptor, c"w".as_ptr());
    if file.is_null() {
        close(descriptor);
        unlink(path.as_ptr());
        return None;
    }
    if fwrite(
        buffer
            .as_ptr()
            .cast(),
        buffer.len(),
        1,
        file,
    ) != 1
    {
        fclose(file);
        unlink(path.as_ptr());
        return None;
    }
    fclose(file);
    let path = BString::from(CStr::from_ptr(path.as_ptr()).to_bytes());
    let mut editor_state = Box::new(SpawnEditorState {
        path: Some(path.clone()),
        pid: -1,
        callback: Rc::new(RefCell::new(Some(callback))),
    });
    // 90% of the window, centered. `sx * 9 / 10 / 2` is never larger than `sx / 2`.
    let width = window.sx * 9 / 10;
    let height = window.sy * 9 / 10;
    let geometry = LayoutGeometry {
        sx: width,
        sy: height,
        xoff: (window.sx / 2 - width / 2) as i32,
        yoff: (window.sy / 2 - height / 2) as i32,
    };
    window_push_zoom(window_pointer, 0, 1);
    let layout_cell = Some(layout_floating_pane(&mut *window_pointer, None, geometry));
    let core = (*client)
        .core_handle
        .expect("client missing core handle");
    let editor = core
        .state()
        .options(crate::config::options::OptionOwner::Global)
        .string(b"editor");
    let editor = c_string_bytes(editor.as_slice());
    let mut command = Vec::with_capacity(editor.len() + path.len() + 1);
    command.extend_from_slice(editor);
    command.push(b' ');
    command.extend_from_slice(&path);
    context.set_session(session_pointer.as_ref());
    context.set_winlink(winlink_pointer.as_ref());
    let active_pane = (&*window_pointer).active();
    context.set_pane(active_pane.as_ref());
    context.layout_cell = layout_cell;
    context.argv = vec![BString::from(command)];
    context.index = -1;
    context.cwd = Some(BString::from(c_string_slice!(_PATH_TMP.as_ptr())));
    context.flags = SPAWN_FLOATING | SPAWN_MODAL | SPAWN_FLOATOVERZOOM;
    let pane_pointer = spawn_pane(&raw mut context, &raw mut cause, None, client);
    if pane_pointer.is_null() {
        free(cause.cast());
        window_pop_zoom(window_pointer);
        return None;
    }
    window_pop_zoom(window_pointer);
    (&mut *(*pane_pointer).options()).set_number(b"remain-on-exit", 0);
    editor_state.pid = (*pane_pointer).pid;
    let cancellation_handle = editor_state.cancellation_handle();
    (*pane_pointer).editor = Some(editor_state);
    Some(cancellation_handle)
}

#[cfg(test)]
mod tests {
    use super::*;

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
