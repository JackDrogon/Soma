pub use crate::app::server_client::client;
use std::ffi::{CStr, CString};
use std::os::fd::{FromRawFd, OwnedFd};
use std::{mem, ptr};

use crate::app::driver::IoContext;
use crate::app::server_client::{server_client_get_cwd, server_client_remove_pane};
use crate::app::server_fn::{server_redraw_window, server_redraw_window_borders, server_status_window};
use crate::command::cmd::{
    CmdError, CmdFlow, CmdResult, argv_words, cmd_free_argv, cmd_log_argv, cmd_stringify_argv,
};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{FindFlags, cmd_find_from_winlink_pane};
use crate::command::cmd_queue::cmdq_complete_pending;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_target};
use crate::config::options::{options_get_number, options_get_string, options_set_number};
use crate::environment::{self as environment, Environment, EnvironmentValue, environ_for_session};
use crate::format::format_single;
use crate::mux::layout::{
    layout_assign_pane, layout_close_pane, layout_floating_pane, layout_free, layout_init,
};
use crate::mux::model::{LayoutNodeKey, ModelHandle, PaneKey, SessionKey, WindowKey};
use crate::mux::names::default_window_name;
pub use crate::mux::session::session;
use crate::mux::session::{session_add_ref, session_group_synchronize_from, session_remove_ref, session_select};
pub use crate::mux::window::layout_geometry;

pub use crate::mux::window::{window, window_pane, winlink};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::pane::{PaneSpawnData, pane_child_exec};
use crate::process::{
    ChildArgv, ChildCString, ChildEnvp, ExecSignalState, PreparedArgv, PreparedEnvironment, PreparedShellArgv0,
    PwdMode,
};

use crate::app::server::clients as server_clients;
use crate::control::control_reset_pane;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_int, event_payload_set_pane, event_payload_set_session,
    event_payload_set_string, event_payload_set_target, event_payload_set_window,
};
use crate::events::{events_fire, events_fire_window, events_fire_winlink};
use crate::mux::resize::default_window_size;

use crate::mux::window::{
    window_add_pane, window_add_ref, window_create, window_destroy_panes, window_pane_fd, window_pane_index,
    window_pane_reset_mode_all, window_pane_resize, window_pane_set_event, window_pop_zoom, window_push_zoom,
    window_redraw_active_switch, window_remove_pane, window_remove_ref, window_set_active_pane, winlink_add,
    winlink_find_by_index, winlink_remove, winlink_set_window, winlink_stack_remove,
};
use crate::ui::window_border::window_set_fill_cells;

use crate::app::log::log_debug;
use crate::app::tmux::{checkshell, find_home, global_options, ptm_fd};
use crate::platform::compat::fdforkpty::fdforkpty;
use crate::platform::libc_bindings::{
    __errno_location, chdir, close, fclose, fdopen, fopen, fread, free, fseeko, ftello, fwrite, getcwd, malloc,
    mkstemp, sigfillset, sigprocmask, strerror, unlink,
};
pub use crate::platform::libc_bindings::{
    __off_t, FILE, SEEK_END, SEEK_SET, SIG_BLOCK, SIG_SETMASK, SIGHUP, SIZE_MAX, cc_t, sigset_t, winsize,
};
use crate::platform::xmalloc::{xasprintf, xcalloc, xsnprintf, xstrdup};
use crate::terminal::screen::{ScreenMode, screen_reinit};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct spawn_editor_state {
    pub path: *mut ::core::ffi::c_char,
    pub pid: i32,
    pub cb: spawn_finish_edit_cb,
    pub arg: *mut ::core::ffi::c_void,
}
pub type spawn_finish_edit_cb =
    Option<unsafe extern "C" fn(*mut ::core::ffi::c_char, usize, *mut ::core::ffi::c_void) -> ()>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct spawn_context {
    pub item: *mut cmdq_item,
    pub s: *mut session,
    pub wl: *mut winlink,
    pub tc: *mut client,
    pub wp0: *mut window_pane,
    pub layout_cell: Option<LayoutNodeKey>,
    pub name: *const ::core::ffi::c_char,
    pub argv: *mut *mut ::core::ffi::c_char,
    pub argc: i32,
    pub environ: *mut Environment,
    pub idx: i32,
    pub cwd: *const ::core::ffi::c_char,
    pub flags: i32,
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{_PATH_BSHELL, _PATH_DEFPATH, _PATH_TMP};
pub const WINDOW_ZOOMED: i32 = 0x8;
pub const WINLINK_BELL: i32 = 0x1;
pub const WINLINK_ACTIVITY: i32 = 0x2;
pub const WINLINK_SILENCE: i32 = 0x4;
pub const WINLINK_ALERTFLAGS: i32 = WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const LAYOUT_CELL_FLOATING: i32 = 0x1;
pub const CLIENT_CONTROL: i32 = 0x2000;
pub const SPAWN_KILL: i32 = 0x1;
pub const SPAWN_DETACHED: i32 = 0x2;
pub const SPAWN_RESPAWN: i32 = 0x4;
pub const SPAWN_NONOTIFY: i32 = 0x10;
pub const SPAWN_EMPTY: i32 = 0x40;
pub const SPAWN_ZOOM: i32 = 0x80;
pub const SPAWN_FLOATING: i32 = 0x100;
pub const SPAWN_MODAL: i32 = 0x800;
pub const SPAWN_FLOATOVERZOOM: i32 = 0x1000;

pub(crate) enum RespawnTarget {
    Pane,
    Window,
}

struct OwnedRespawnArgv {
    argc: i32,
    argv: *mut *mut ::core::ffi::c_char,
}

impl Drop for OwnedRespawnArgv {
    fn drop(&mut self) {
        unsafe {
            if !self
                .argv
                .is_null()
            {
                cmd_free_argv(self.argc, self.argv);
            }
        }
    }
}

struct OwnedRespawnEnvironment(*mut Environment);

impl Drop for OwnedRespawnEnvironment {
    fn drop(&mut self) {
        unsafe { environment::environ_free(self.0) }
    }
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
                        .map(|w| w as *mut window)
                });
            if let Some(window) = window {
                window_remove_ref(window, b"respawn request\0".as_ptr() as *const ::core::ffi::c_char);
            }
            let session = self
                .model
                .with_registry(|registry| {
                    registry
                        .session_mut(self.session)
                        .map(|s| s as *mut session)
                });
            if let Some(session) = session {
                session_remove_ref(session, b"respawn request\0".as_ptr() as *const ::core::ffi::c_char);
            }
        }
    }
}

pub(crate) struct OwnedRespawnRequest {
    item: *mut cmdq_item,
    pins: RespawnModelPins,
    session: SessionKey,
    window: WindowKey,
    pane: Option<PaneKey>,
    window_index: i32,
    argv: OwnedRespawnArgv,
    environment: OwnedRespawnEnvironment,
    cwd: Option<CString>,
    flags: i32,
}

unsafe fn respawn_snapshot_cwd(
    core: ModelHandle,
    item: *mut cmdq_item,
    requested_cwd: *const ::core::ffi::c_char,
) -> Option<CString> {
    if requested_cwd.is_null() {
        return None;
    }

    let client = cmdq_get_client(item);
    let target_session = cmdq_get_target(item).session();
    let mut cwd =
        format_single(core, item, requested_cwd, client, target_session, ptr::null_mut(), ptr::null_mut());
    if *cwd != '/' as ::core::ffi::c_char {
        let mut absolute = ptr::null_mut();
        xasprintf(
            &raw mut absolute,
            b"%s%s%s\0".as_ptr() as *const ::core::ffi::c_char,
            server_client_get_cwd(client, target_session),
            if *cwd != '\0' as ::core::ffi::c_char {
                b"/\0".as_ptr() as *const ::core::ffi::c_char
            } else {
                b"\0".as_ptr() as *const ::core::ffi::c_char
            },
            cwd,
        );
        free(cwd.cast());
        cwd = absolute;
    }
    let owned = CStr::from_ptr(cwd).to_owned();
    free(cwd.cast());
    Some(owned)
}

unsafe fn respawn_snapshot_client_path(environment: *mut Environment, item: *mut cmdq_item) {
    let client = cmdq_get_client(item);
    if client.is_null()
        || !(*client)
            .session
            .is_null()
    {
        return;
    }
    let Some(entry) =
        environment::find_entry((*client).environ, b"PATH\0".as_ptr() as *const ::core::ffi::c_char)
    else {
        return;
    };
    let value = match entry.value() {
        EnvironmentValue::Cleared => ptr::null(),
        EnvironmentValue::Value(value) => value.as_ptr(),
    };
    environment::set_value(environment, b"PATH\0".as_ptr() as *const ::core::ffi::c_char, value, false);
}

pub(crate) unsafe fn prepare_respawn_request(
    item: *mut cmdq_item,
    session: *mut session,
    winlink: *mut winlink,
    target_pane: *mut window_pane,
    argc: i32,
    argv: *mut *mut ::core::ffi::c_char,
    environment: *mut Environment,
    requested_cwd: *const ::core::ffi::c_char,
    flags: i32,
    target: RespawnTarget,
) -> Result<OwnedRespawnRequest, *mut ::core::ffi::c_char> {
    // Preparing the request pins the session and window; the link itself is only read.
    let winlink = &*winlink;
    let window = winlink.window();
    let pane = match target {
        RespawnTarget::Pane => {
            let pane = target_pane;
            if window_pane_fd(pane).is_some() && flags & SPAWN_KILL == 0 {
                let mut index = 0;
                let mut cause = ptr::null_mut();
                window_pane_index(pane, &raw mut index);
                xasprintf(
                    &raw mut cause,
                    b"pane %s:%d.%u still active\0".as_ptr() as *const ::core::ffi::c_char,
                    (*session)
                        .name
                        .as_ptr(),
                    winlink.idx,
                    index,
                );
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
                        let mut cause = ptr::null_mut();
                        xasprintf(
                            &raw mut cause,
                            b"window %s:%d still active\0".as_ptr() as *const ::core::ffi::c_char,
                            (*session)
                                .name
                                .as_ptr(),
                            winlink.idx,
                        );
                        return Err(cause);
                    }
                    pane = crate::mux::window::window_pane_next(window, pane);
                }
            }
            None
        }
    };

    let model = (*window)
        .model
        .expect("registered respawn window must have a model owner");
    let cwd = respawn_snapshot_cwd(model, item, requested_cwd);
    respawn_snapshot_client_path(environment, item);
    let session_key = (*session)
        .key
        .expect("registered respawn session must have a key");
    let window_key = (*window)
        .key
        .expect("registered respawn window must have a key");
    session_add_ref(session, b"respawn request\0".as_ptr() as *const ::core::ffi::c_char);
    window_add_ref(window, b"respawn request\0".as_ptr() as *const ::core::ffi::c_char);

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
        argv: OwnedRespawnArgv {
            argc,
            argv,
        },
        environment: OwnedRespawnEnvironment(environment),
        cwd,
        flags,
    };
    Ok(request)
}

unsafe fn respawn_target_pointers(
    request: &OwnedRespawnRequest,
) -> Option<(*mut session, *mut winlink, *mut window_pane)> {
    let model = request
        .pins
        .model;
    let (session, window, pane) = model.with_registry(|registry| {
        let session = registry.session_mut(request.session)? as *mut session;
        let window = registry.window_mut(request.window)? as *mut window;
        let pane = match request.pane {
            Some(key) => registry.pane_mut(key)? as *mut window_pane,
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

unsafe fn run_respawn_request(request: &OwnedRespawnRequest) -> CmdResult {
    let item = request.item;
    let mut retval = Err(CmdError);
    let mut cause = ptr::null_mut();

    if let Some((session, winlink, pane)) = respawn_target_pointers(&request) {
        let mut context = spawn_context {
            item: ptr::null_mut(),
            s: session,
            wl: winlink,
            tc: ptr::null_mut(),
            wp0: pane,
            layout_cell: None,
            name: ptr::null(),
            argv: request
                .argv
                .argv,
            argc: request
                .argv
                .argc,
            environ: request
                .environment
                .0,
            idx: -1,
            cwd: request
                .cwd
                .as_ref()
                .map_or(ptr::null(), |cwd| cwd.as_ptr()),
            flags: request.flags,
        };
        let succeeded = if request
            .pane
            .is_some()
        {
            let spawned = spawn_pane(&raw mut context, &raw mut cause);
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
            let spawned = spawn_window(&raw mut context, &raw mut cause);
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
        cause = xstrdup(b"target no longer exists\0".as_ptr() as *const ::core::ffi::c_char);
    }

    if retval.is_err() {
        let respawning_pane = request
            .pane
            .is_some();
        cmdq_error_fmt(item, |message| {
            message.bytes(if respawning_pane {
                b"respawn pane failed: ".as_slice()
            } else {
                b"respawn window failed: ".as_slice()
            });
            message.c_str(cause);
        });
    }
    free(cause.cast());
    retval
}

pub(crate) unsafe fn commit_respawn_request_now(request: OwnedRespawnRequest) -> CmdResult {
    let retval = run_respawn_request(&request);
    drop(request);
    retval
}

pub(crate) unsafe fn commit_respawn_request(request: OwnedRespawnRequest, io: &mut IoContext<'_>) -> bool {
    let item = request.item;
    let retval = run_respawn_request(&request);
    drop(request);
    cmdq_complete_pending(item, retval, io)
}

pub(crate) unsafe fn cancel_respawn_request(request: OwnedRespawnRequest, io: &mut IoContext<'_>) -> bool {
    let item = request.item;
    let respawning_pane = request
        .pane
        .is_some();
    cmdq_error_fmt(item, |message| {
        message.bytes(if respawning_pane {
            b"respawn pane failed: target no longer exists".as_slice()
        } else {
            b"respawn window failed: target no longer exists".as_slice()
        });
    });
    drop(request);
    cmdq_complete_pending(item, Err(CmdError), io)
}

unsafe extern "C" fn spawn_log(mut from: *const ::core::ffi::c_char, mut sc: *mut spawn_context) {
    let mut s: *mut session = (*sc).s;
    let mut wl: *mut winlink = (*sc).wl;
    let mut wp0: *mut window_pane = (*sc).wp0;
    let mut name: *const ::core::ffi::c_char = if (*sc)
        .name
        .is_null()
    {
        b"none\0".as_ptr() as *const ::core::ffi::c_char
    } else {
        (*sc).name
    };
    let mut tmp: [::core::ffi::c_char; 128] = [0; 128];
    log_debug(b"%s: name=%s, flags=%#x\0".as_ptr() as *const ::core::ffi::c_char, from, name, (*sc).flags);
    if !wl.is_null() && !wp0.is_null() {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=%d wp0=%%%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*wl).idx,
            (*wp0)
                .id
                .get(),
        );
    } else if !wl.is_null() {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=%d wp0=none\0".as_ptr() as *const ::core::ffi::c_char,
            (*wl).idx,
        );
    } else if !wp0.is_null() {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=none wp0=%%%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp0)
                .id
                .get(),
        );
    } else {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=none wp0=none\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    log_debug(
        b"%s: s=$%u %s idx=%d\0".as_ptr() as *const ::core::ffi::c_char,
        from,
        (*s).id
            .get(),
        &raw mut tmp as *mut ::core::ffi::c_char,
        (*sc).idx,
    );
}
unsafe fn spawn_fire_pane_created(sc: *mut spawn_context, wp: *mut window_pane) {
    let mut ep: *mut event_payload = ptr::null_mut();
    let mut target = cmd_find_state::default();
    let mut cmd: *mut ::core::ffi::c_char = ptr::null_mut();
    let context = &*sc;
    let pane = &mut *wp;
    let cwd = pane
        .cwd
        .as_ref();
    ep = event_payload_create();
    cmd_find_from_winlink_pane(&mut target, context.wl, wp, FindFlags::empty());
    event_payload_set_target(ep, &target);
    event_payload_set_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char, context.s);
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, pane.window());
    let winlink = &*context.wl;
    event_payload_set_int(ep, b"window_index\0".as_ptr() as *const ::core::ffi::c_char, winlink.idx);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    if !pane
        .argv
        .is_empty()
    {
        let mut pointers = pane.argv_pointers();
        cmd = cmd_stringify_argv(pointers.len() as i32, pointers.as_mut_ptr());
    }
    if !cmd.is_null() && *cmd as i32 != '\0' as i32 {
        event_payload_set_string(ep, c"pane_command".as_ptr(), |value| value.c_str(cmd));
    } else if let Some(shell) = pane
        .shell
        .as_ref()
    {
        event_payload_set_string(ep, c"pane_command".as_ptr(), |value| value.c_str(shell.as_ptr()));
    }
    free(cmd as *mut ::core::ffi::c_void);
    if let Some(cwd) = cwd {
        event_payload_set_string(ep, c"pane_current_path".as_ptr(), |value| value.c_str(cwd.as_ptr()));
    }
    if context.flags & SPAWN_EMPTY != 0 {
        event_payload_set_int(ep, b"created_empty\0".as_ptr() as *const ::core::ffi::c_char, 1 as i32);
    } else {
        event_payload_set_int(ep, b"created_empty\0".as_ptr() as *const ::core::ffi::c_char, 0 as i32);
    }
    if context.flags & SPAWN_RESPAWN != 0 {
        event_payload_set_int(ep, b"created_respawn\0".as_ptr() as *const ::core::ffi::c_char, 1 as i32);
    } else {
        event_payload_set_int(ep, b"created_respawn\0".as_ptr() as *const ::core::ffi::c_char, 0 as i32);
    }
    events_fire(b"pane-created\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_window(
    mut sc: *mut spawn_context,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut winlink {
    let mut s: *mut session = (*sc).s;
    let mut w: *mut window = ptr::null_mut();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut idx: i32 = (*sc).idx;
    let mut sx: u32 = 0;
    let mut sy: u32 = 0;
    let mut xpixel: u32 = 0;
    let mut ypixel: u32 = 0;
    spawn_log(b"spawn_window\0".as_ptr() as *const ::core::ffi::c_char, sc);
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        let context = &*sc;
        let winlink = &*context.wl;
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
                xasprintf(
                    cause,
                    b"window %s:%d still active\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name
                        .as_ptr(),
                    window_index,
                );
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
                xasprintf(
                    cause,
                    b"window %s:%d close pending\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name
                        .as_ptr(),
                    window_index,
                );
                return ptr::null_mut();
            }
            wp = crate::mux::window::window_pane_next(w, wp);
        }
        (*sc).wp0 = crate::mux::window::window_pane_first(w);
        let retained_pane_pointer = (*sc).wp0;
        let retained_pane = &*retained_pane_pointer;
        let retained_key = retained_pane.model_key();
        {
            let window = &mut *w;
            window
                .panes
                .remove(0);
        }
        layout_free(&mut *w, false);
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
    if !(*sc).flags & SPAWN_RESPAWN != 0 && idx != -1 as i32 {
        wl = winlink_find_by_index(&raw mut (*s).windows, idx);
        if !wl.is_null() && !(*sc).flags & SPAWN_KILL != 0 {
            xasprintf(cause, b"index %d in use\0".as_ptr() as *const ::core::ffi::c_char, idx);
            return ptr::null_mut();
        }
        if !wl.is_null() {
            (*wl).flags &= !WINLINK_ALERTFLAGS;
            events_fire_winlink(b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char, wl);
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
        if idx == -1 as i32 {
            idx = (-1 as i64
                - options_get_number((*s).options, b"base-index\0".as_ptr() as *const ::core::ffi::c_char))
                as i32;
        }
        (*sc).wl = winlink_add(&raw mut (*s).windows, idx);
        if (*sc)
            .wl
            .is_null()
        {
            xasprintf(cause, b"couldn't add window %d\0".as_ptr() as *const ::core::ffi::c_char, idx);
            return ptr::null_mut();
        }
        default_window_size(
            (*sc).tc,
            s,
            ptr::null_mut(),
            &raw mut sx,
            &raw mut sy,
            &raw mut xpixel,
            &raw mut ypixel,
            -1 as i32,
        );
        w = window_create(
            (*s).model
                .expect("registered session must have a model owner"),
            sx,
            sy,
            xpixel,
            ypixel,
        );
        if w.is_null() {
            winlink_remove(&raw mut (*s).windows, (*sc).wl);
            xasprintf(cause, b"couldn't create window %d\0".as_ptr() as *const ::core::ffi::c_char, idx);
            return ptr::null_mut();
        }
        let session = &mut *s;
        if session
            .current()
            .is_null()
        {
            session.assign_current(
                (*sc)
                    .wl
                    .as_ref(),
            );
        }
        let context = &*sc;
        let winlink = &mut *context.wl;
        winlink.set_session(session);
        (*w).latest = (*sc).tc as *mut ::core::ffi::c_void;
        winlink_set_window((*sc).wl, w);
    } else {
        w = ptr::null_mut();
    }
    (*sc).flags |= SPAWN_NONOTIFY;
    wp = spawn_pane(sc, cause);
    if wp.is_null() {
        if !(*sc).flags & SPAWN_RESPAWN != 0 {
            winlink_remove(&raw mut (*s).windows, (*sc).wl);
        }
        return ptr::null_mut();
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        free((*w).name as *mut ::core::ffi::c_void);
        if (*sc)
            .name
            .is_null()
        {
            (*w).name = default_window_name(w);
        } else {
            (*w).name = xstrdup((*sc).name);
            options_set_number(
                (*w).options,
                b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
                0 as i64,
            );
        }
        window_set_fill_cells(w);
    }
    if !(*sc).flags & SPAWN_DETACHED != 0 {
        let context = &*sc;
        let winlink = &*context.wl;
        session_select(s, winlink.idx);
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        events_fire_window(b"window-created\0".as_ptr() as *const ::core::ffi::c_char, w);
        events_fire_winlink(b"window-linked\0".as_ptr() as *const ::core::ffi::c_char, (*sc).wl);
    }
    session_group_synchronize_from(s);
    return (*sc).wl;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_pane(
    mut sc: *mut spawn_context,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut window_pane {
    let mut item: *mut cmdq_item = (*sc).item;
    let mut c: *mut client = ptr::null_mut();
    let mut r#loop: *mut client = ptr::null_mut();
    let mut s: *mut session = (*sc).s;
    let mut ts: *mut session = ptr::null_mut();
    let context = &*sc;
    let winlink = &*context.wl;
    let mut w: *mut window = winlink.window();
    let mut new_wp: *mut window_pane = ptr::null_mut();
    let mut child: *mut Environment = ptr::null_mut();
    let mut argv: *mut *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cwd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut new_cwd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut path: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut cmd: *const ::core::ffi::c_char = ptr::null();
    let mut tmp: *const ::core::ffi::c_char = ptr::null();
    let mut home: *const ::core::ffi::c_char = find_home();
    let mut actual_cwd: *const ::core::ffi::c_char = ptr::null();
    let mut argc: i32 = 0;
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
    if !item.is_null() {
        ts = cmdq_get_target(item).session();
        c = cmdq_get_client(item);
    } else {
        ts = s;
        c = (*sc).tc;
    }
    spawn_log(b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char, sc);
    if (*sc).flags & SPAWN_MODAL != 0 {
        if !(*sc).flags & SPAWN_FLOATING != 0 {
            xasprintf(cause, b"modal pane must be floating\0".as_ptr() as *const ::core::ffi::c_char);
            return ptr::null_mut();
        }
        let window = &*w;
        if !window
            .modal()
            .is_null()
        {
            xasprintf(cause, b"window already has a modal pane\0".as_ptr() as *const ::core::ffi::c_char);
            return ptr::null_mut();
        }
    }
    if !(*sc)
        .cwd
        .is_null()
    {
        if !item.is_null() {
            cwd = format_single(
                (*w).model
                    .expect("spawn window missing model handle"),
                item,
                (*sc).cwd,
                c,
                ts,
                ptr::null_mut(),
                ptr::null_mut(),
            );
        } else {
            cwd = xstrdup((*sc).cwd);
        }
        if *cwd as i32 != '/' as i32 {
            xasprintf(
                &raw mut new_cwd,
                b"%s%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                server_client_get_cwd(c, ts),
                if *cwd as i32 != '\0' as i32 {
                    b"/\0".as_ptr() as *const ::core::ffi::c_char
                } else {
                    b"\0".as_ptr() as *const ::core::ffi::c_char
                },
                cwd,
            );
            free(cwd as *mut ::core::ffi::c_void);
            cwd = new_cwd;
        }
    } else if !(*sc).flags & SPAWN_RESPAWN != 0 {
        cwd = xstrdup(server_client_get_cwd(c, ts));
    } else {
        cwd = ptr::null_mut();
    }
    hlimit = options_get_number((*s).options, b"history-limit\0".as_ptr() as *const ::core::ffi::c_char) as u32;
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        let pane_pointer = (*sc).wp0;
        if window_pane_fd(pane_pointer).is_some() && !(*sc).flags & SPAWN_KILL != 0 {
            window_pane_index(pane_pointer, &raw mut idx);
            let context = &*sc;
            let winlink = &*context.wl;
            xasprintf(
                cause,
                b"pane %s:%d.%u still active\0".as_ptr() as *const ::core::ffi::c_char,
                (*s).name
                    .as_ptr(),
                winlink.idx,
                idx,
            );
            free(cwd as *mut ::core::ffi::c_void);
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
            let context = &*sc;
            let winlink = &*context.wl;
            xasprintf(
                cause,
                b"pane %s:%d.%u close pending\0".as_ptr() as *const ::core::ffi::c_char,
                (*s).name
                    .as_ptr(),
                winlink.idx,
                idx,
            );
            free(cwd as *mut ::core::ffi::c_void);
            return ptr::null_mut();
        }
        window_pane_reset_mode_all(pane_pointer);
        let pane = &mut *pane_pointer;
        screen_reinit(&raw mut pane.base, false);
        drop(
            pane.ictx
                .take(),
        );
        pane.offset
            .used = 0 as usize;
        pane.base_offset = 0 as usize;
        pane.pipe_offset
            .used = 0 as usize;
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if (*r#loop).flags & CLIENT_CONTROL as u64 != 0 {
                control_reset_pane(r#loop, pane_pointer);
            }
            r#loop = (*r#loop)
                .entry
                .tqe_next;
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
            new_wp = window_add_pane(w, (*sc).wp0, hlimit, (*sc).flags);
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
    if (*sc).argc == 0 as i32 && !(*sc).flags & SPAWN_RESPAWN != 0 {
        cmd = options_get_string((*s).options, b"default-command\0".as_ptr() as *const ::core::ffi::c_char);
        if !cmd.is_null() && *cmd as i32 != '\0' as i32 {
            argc = 1 as i32;
            argv = &raw mut cmd as *mut *mut ::core::ffi::c_char;
        } else {
            argc = 0 as i32;
            argv = ptr::null_mut();
        }
    } else {
        argc = (*sc).argc;
        argv = (*sc).argv;
    }
    if !cwd.is_null() {
        (*new_wp).cwd = Some(CStr::from_ptr(cwd).to_owned());
        free(cwd.cast());
    }
    if argc > 0 as i32 {
        (*new_wp).argv = (0..argc)
            .map(|index| CStr::from_ptr(*argv.offset(index as isize)).to_owned())
            .collect();
    }
    child = environ_for_session(s, true);
    if !(*sc)
        .environ
        .is_null()
    {
        environment::environ_copy((*sc).environ, child);
    }
    environment::environ_set(child, b"TMUX_PANE\0".as_ptr() as *const ::core::ffi::c_char, false, |formatted| {
        write!(
            formatted,
            "%{}",
            (*new_wp)
                .id
                .get()
        )
    });
    if !c.is_null()
        && (*c)
            .session
            .is_null()
    {
        if let Some(ee) = environment::find_entry((*c).environ, b"PATH\0".as_ptr() as *const ::core::ffi::c_char)
        {
            let value = match ee.value() {
                EnvironmentValue::Cleared => ptr::null(),
                EnvironmentValue::Value(value) => value.as_ptr(),
            };
            environment::set_value(child, b"PATH\0".as_ptr() as *const ::core::ffi::c_char, value, false);
        }
    }
    if environment::find_entry(child, b"PATH\0".as_ptr() as *const ::core::ffi::c_char).is_none() {
        environment::set_value(
            child,
            b"PATH\0".as_ptr() as *const ::core::ffi::c_char,
            _PATH_DEFPATH.as_ptr(),
            false,
        );
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        tmp = options_get_string((*s).options, b"default-shell\0".as_ptr() as *const ::core::ffi::c_char);
        if checkshell(tmp) == 0 {
            tmp = _PATH_BSHELL.as_ptr();
        }
        (*new_wp).shell = Some(CStr::from_ptr(tmp).to_owned());
    }
    let shell = (*new_wp)
        .shell
        .as_ref()
        .expect("spawned pane has a shell")
        .as_ptr();
    let cwd = (*new_wp)
        .cwd
        .as_ref()
        .expect("spawned pane has a cwd")
        .as_ptr();
    environment::set_value(child, b"SHELL\0".as_ptr() as *const ::core::ffi::c_char, shell, false);
    log_debug(
        b"%s: shell=%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char,
        shell,
    );
    let mut pane_argv = (*new_wp).argv_pointers();
    if !pane_argv.is_empty() {
        cp = cmd_stringify_argv(pane_argv.len() as i32, pane_argv.as_mut_ptr());
        log_debug(
            b"%s: cmd=%s\0".as_ptr() as *const ::core::ffi::c_char,
            b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char,
            cp,
        );
        free(cp as *mut ::core::ffi::c_void);
    }
    log_debug(
        b"%s: cwd=%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char,
        cwd,
    );
    cmd_log_argv(&argv_words(pane_argv.len() as i32, pane_argv.as_mut_ptr()), c"spawn_pane");
    (*child).log_variables("spawn_pane: environment ");
    let pane = &*new_wp;
    let grid = &*pane
        .base
        .grid;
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
                .unwrap_or_else(|| ChildCString::failed(shell))
        } else {
            ChildCString::borrowed(ptr::null())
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
        let key =
            options_get_number(global_options, b"backspace\0".as_ptr() as *const ::core::ffi::c_char) as u64;
        let backspace = if key >= 0x7f { 0x7f as cc_t } else { key as cc_t };
        let signal_state = ExecSignalState::prepare(oldset);
        if !getcwd(&raw mut path as *mut ::core::ffi::c_char, size_of::<[::core::ffi::c_char; 4096]>()).is_null()
        {
            if chdir(cwd) == 0 as i32 {
                actual_cwd = cwd;
            } else if !home.is_null() && chdir(home) == 0 as i32 {
                actual_cwd = home;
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
        } else if argv_view.prep_failed()
            || argv_view
                .pointers()
                .is_null()
            || (*argv_view.pointers()).is_null()
        {
            None
        } else {
            Some(CStr::from_ptr(*argv_view.pointers()))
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
        (*new_wp).pid = fdforkpty(ptm_fd, &raw mut pane_fd, tty_name.as_mut_ptr(), ptr::null_mut(), &raw mut ws);
        if (*new_wp).pid == -1 as i32 {
            let spawn_error = *__errno_location();
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PANE,
                -1,
                spawn_error,
            ));
            xasprintf(cause, b"fork failed: %s\0".as_ptr() as *const ::core::ffi::c_char, strerror(spawn_error));
            if !(*sc).flags & SPAWN_RESPAWN != 0 {
                server_client_remove_pane(new_wp);
                layout_close_pane(new_wp);
                window_remove_pane(w, new_wp);
            }
            sigprocmask(SIG_SETMASK, &raw mut oldset, ptr::null_mut());
            environment::environ_free(child);
            return ptr::null_mut();
        }
        if (*new_wp).pid != 0 as i32 {
            (*new_wp).tty = CStr::from_ptr(tty_name.as_ptr()).to_owned();
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PANE,
                (*new_wp).pid,
                0,
            ));
            if !actual_cwd.is_null()
                && chdir(&raw mut path as *mut ::core::ffi::c_char) != 0 as i32
                && (home.is_null() || chdir(home) != 0 as i32)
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
    environment::environ_free(child);
    spawn_fire_pane_created(sc, new_wp);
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
        events_fire_window(b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char, w);
    }
    return new_wp;
}
unsafe extern "C" fn spawn_editor_free(mut es: *mut spawn_editor_state) {
    unlink((*es).path);
    free((*es).path as *mut ::core::ffi::c_void);
    free(es as *mut ::core::ffi::c_void);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_cancel_editor(mut es: *mut spawn_editor_state) {
    if es.is_null() {
        return;
    }
    (*es).cb = None;
    (*es).arg = NULL;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_get_editor_pid(mut es: *mut spawn_editor_state) -> i32 {
    if es.is_null() {
        return -1 as i32;
    }
    return (*es).pid;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_editor_finish(mut wp: *mut window_pane) {
    let mut es: *mut spawn_editor_state = (*wp).editor;
    let mut f: *mut FILE = ptr::null_mut();
    let mut buf: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut len: i64 = 0 as i64;
    let mut status: i32 = 128 as i32 + SIGHUP;
    if es.is_null() {
        return;
    }
    (*wp).editor = ptr::null_mut();
    if (*wp)
        .flags
        .contains(crate::mux::window::PaneFlags::STATUSREADY)
    {
        if (*wp).status & 0x7f as i32 == 0 as i32 {
            status = ((*wp).status & 0xff00 as i32) >> 8 as i32;
        } else if (((*wp).status & 0x7f as i32) + 1 as i32) as i8 as i32 >> 1 as i32 > 0 as i32 {
            status = ((*wp).status & 0x7f as i32) + 128 as i32;
        }
    }
    if (*es)
        .cb
        .is_none()
    {
        spawn_editor_free(es);
        return;
    }
    if status != 0 as i32 {
        (*es)
            .cb
            .expect("non-null function pointer")(ptr::null_mut(), 0 as usize, (*es).arg);
        spawn_editor_free(es);
        return;
    }
    f = fopen((*es).path, b"r\0".as_ptr() as *const ::core::ffi::c_char);
    if !f.is_null() {
        if fseeko(f, 0 as __off_t, SEEK_END) == 0 as i32 {
            len = ftello(f) as i64;
            if len > 0 as i64 && len as u64 <= SIZE_MAX as u64 {
                if fseeko(f, 0 as __off_t, SEEK_SET) == 0 as i32 {
                    buf = malloc(len as usize) as *mut ::core::ffi::c_char;
                    if !buf.is_null()
                        && fread(buf as *mut ::core::ffi::c_void, len as usize, 1 as usize, f) != 1usize
                    {
                        free(buf as *mut ::core::ffi::c_void);
                        buf = ptr::null_mut();
                        len = 0 as i64;
                    }
                }
            } else {
                len = 0 as i64;
            }
        }
        fclose(f);
    }
    (*es)
        .cb
        .expect("non-null function pointer")(buf, len as usize, (*es).arg);
    spawn_editor_free(es);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_editor(
    mut c: *mut client,
    mut buf: *const ::core::ffi::c_char,
    mut len: usize,
    mut cb: spawn_finish_edit_cb,
    mut arg: *mut ::core::ffi::c_void,
) -> *mut spawn_editor_state {
    let mut es: *mut spawn_editor_state = ptr::null_mut();
    let mut sc: spawn_context = spawn_context {
        item: ptr::null_mut(),
        s: ptr::null_mut(),
        wl: ptr::null_mut(),
        tc: ptr::null_mut(),
        wp0: ptr::null_mut(),
        layout_cell: None,
        name: ptr::null(),
        argv: ptr::null_mut(),
        argc: 0,
        environ: ptr::null_mut(),
        idx: 0,
        cwd: ptr::null(),
        flags: 0,
    };
    let mut s: *mut session = (*c).session;
    let session = &*s;
    let mut wl: *mut winlink = session.current();
    let winlink = &*wl;
    let mut w: *mut window = winlink.window();
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut layout_cell = None;
    let mut lg: layout_geometry = layout_geometry {
        sx: 0,
        sy: 0,
        xoff: 0,
        yoff: 0,
    };
    let mut env: *mut Environment = ptr::null_mut();
    let mut f: *mut FILE = ptr::null_mut();
    let mut cmd: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut cause: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut path: [::core::ffi::c_char; 19] =
        mem::transmute::<[u8; 19], [::core::ffi::c_char; 19]>(*b"/tmp/tmux.XXXXXXXX\0");
    let mut editor: *const ::core::ffi::c_char = ptr::null();
    let mut fd: i32 = 0;
    let window = &*w;
    if !window
        .modal()
        .is_null()
    {
        return ptr::null_mut();
    }
    editor = options_get_string(global_options, b"editor\0".as_ptr() as *const ::core::ffi::c_char);
    fd = mkstemp(&raw mut path as *mut ::core::ffi::c_char);
    if fd == -1 as i32 {
        return ptr::null_mut();
    }
    f = fdopen(fd, b"w\0".as_ptr() as *const ::core::ffi::c_char);
    if f.is_null() {
        close(fd);
        unlink(&raw mut path as *mut ::core::ffi::c_char);
        return ptr::null_mut();
    }
    if fwrite(buf as *const ::core::ffi::c_void, len, 1 as usize, f) != 1usize {
        fclose(f);
        unlink(&raw mut path as *mut ::core::ffi::c_char);
        return ptr::null_mut();
    }
    fclose(f);
    es = xcalloc(1 as usize, size_of::<spawn_editor_state>()) as *mut spawn_editor_state;
    (*es).path = xstrdup(&raw mut path as *mut ::core::ffi::c_char);
    (*es).cb = cb;
    (*es).arg = arg;
    // 90% of the window, centered. `sx * 9 / 10 / 2` is never larger than `sx / 2`.
    lg.sx = window.sx * 9 / 10;
    lg.sy = window.sy * 9 / 10;
    lg.xoff = (window.sx / 2 - lg.sx / 2) as i32;
    lg.yoff = (window.sy / 2 - lg.sy / 2) as i32;
    window_push_zoom(w, 0 as i32, 1 as i32);
    layout_cell = Some(layout_floating_pane(&mut *w, None, lg));
    xasprintf(
        &raw mut cmd,
        b"%s %s\0".as_ptr() as *const ::core::ffi::c_char,
        editor,
        &raw mut path as *mut ::core::ffi::c_char,
    );
    env = environment::environ_create();
    sc.s = s;
    sc.wl = wl;
    sc.tc = c;
    let window = &*w;
    sc.wp0 = window.active();
    sc.layout_cell = layout_cell;
    sc.argc = 1 as i32;
    sc.argv = &raw mut cmd;
    sc.environ = env;
    sc.idx = -1 as i32;
    sc.cwd = _PATH_TMP.as_ptr();
    sc.flags = SPAWN_FLOATING | SPAWN_MODAL | SPAWN_FLOATOVERZOOM;
    wp = spawn_pane(&raw mut sc, &raw mut cause);
    free(cmd as *mut ::core::ffi::c_void);
    environment::environ_free(env);
    if wp.is_null() {
        free(cause as *mut ::core::ffi::c_void);
        window_pop_zoom(w);
        spawn_editor_free(es);
        return ptr::null_mut();
    }
    window_pop_zoom(w);
    options_set_number((*wp).options, b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char, 0 as i64);
    (*es).pid = (*wp).pid;
    (*wp).editor = es as *mut spawn_editor_state;
    return es;
}
