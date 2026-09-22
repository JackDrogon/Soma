pub use crate::app::server_client::client;
use std::ffi::{CStr, CString};

use crate::app::driver::IoContext;
use crate::app::server_client::{server_client_get_cwd, server_client_remove_pane};
use crate::command::cmd::cmd_retval;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_queue::cmdq_complete_pending;
pub use crate::command::cmd_queue::cmdq_item;
use crate::command::cmd_queue::{cmdq_error_fmt, cmdq_get_client, cmdq_get_target};
pub use crate::config::options::options;
use crate::environment::{self as environment, EnvironmentValue, environ};
use crate::format::format_single;
use crate::mux::layout::layout_floating_pane;
use crate::mux::model::{ModelHandle, PaneKey, SessionKey, WindowKey};
pub use crate::mux::session::session;
use crate::mux::session::{session_add_ref, session_remove_ref};
pub use crate::mux::window::layout_cell;
pub use crate::mux::window::layout_geometry;
pub use crate::mux::window::{window, window_pane, winlink, winlink_stack, winlinks};
use crate::process::exec::{ChildExec, PreparedExec};
use crate::process::pane::{PaneSpawnData, pane_child_exec};
use crate::process::{
    ChildArgv, ChildCString, ChildEnvp, ExecSignalState, PreparedArgv, PreparedEnvironment,
    PreparedShellArgv0, PwdMode,
};
pub use crate::terminal::input::input_ctx;
use crate::terminal::input::input_free;
pub use crate::terminal::screen::screen;

pub use crate::config::options::options_entry;

use crate::app::server::clients as server_clients;
use crate::control::control_reset_pane;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_set_int, event_payload_set_pane, event_payload_set_session,
    event_payload_set_string, event_payload_set_target, event_payload_set_window,
};
use crate::events::{events_fire, events_fire_window, events_fire_winlink};
use crate::mux::resize::default_window_size;

use crate::mux::window::{window_add_ref, window_create, window_remove_ref};

unsafe extern "C" {
    unsafe fn fdforkpty(
        _: ::core::ffi::c_int,
        _: *mut ::core::ffi::c_int,
        _: *mut ::core::ffi::c_char,
        _: *mut termios,
        _: *mut winsize,
    ) -> pid_t;
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn xasprintf(
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    unsafe fn xsnprintf(
        _: *mut ::core::ffi::c_char,
        _: size_t,
        _: *const ::core::ffi::c_char,
        ...
    ) -> ::core::ffi::c_int;
    static mut global_options: *mut options;
    static mut ptm_fd: ::core::ffi::c_int;
    unsafe fn checkshell(_: *const ::core::ffi::c_char) -> ::core::ffi::c_int;
    unsafe fn find_home() -> *const ::core::ffi::c_char;
    unsafe fn options_get_string(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> *const ::core::ffi::c_char;
    unsafe fn options_get_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
    ) -> ::core::ffi::c_longlong;
    unsafe fn options_set_number(
        _: *mut options,
        _: *const ::core::ffi::c_char,
        _: ::core::ffi::c_longlong,
    ) -> *mut options_entry;
    unsafe fn environ_for_session(_: *mut session, _: ::core::ffi::c_int) -> *mut environ;
    unsafe fn cmd_find_from_winlink_pane(
        _: *mut cmd_find_state,
        _: *mut winlink,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    );
    unsafe fn cmd_log_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
        _: *const ::core::ffi::c_char,
        ...
    );
    unsafe fn cmd_copy_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut *mut ::core::ffi::c_char;
    unsafe fn cmd_free_argv(_: ::core::ffi::c_int, _: *mut *mut ::core::ffi::c_char);
    unsafe fn cmd_stringify_argv(
        _: ::core::ffi::c_int,
        _: *mut *mut ::core::ffi::c_char,
    ) -> *mut ::core::ffi::c_char;
    unsafe fn screen_reinit(_: *mut screen, _: ::core::ffi::c_int);
    unsafe fn winlink_find_by_index(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn winlink_add(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn winlink_set_window(_: *mut winlink, _: *mut window);
    unsafe fn winlink_remove(_: *mut winlinks, _: *mut winlink);
    unsafe fn winlink_stack_remove(_: *mut winlink_stack, _: *mut winlink);
    unsafe fn window_pane_set_event(_: *mut window_pane);
    unsafe fn window_set_active_pane(
        _: *mut window,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn window_redraw_active_switch(_: *mut window, _: *mut window_pane);
    unsafe fn window_add_pane(
        _: *mut window,
        _: *mut window_pane,
        _: u_int,
        _: ::core::ffi::c_int,
    ) -> *mut window_pane;
    unsafe fn window_push_zoom(
        _: *mut window,
        _: ::core::ffi::c_int,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn window_pop_zoom(_: *mut window) -> ::core::ffi::c_int;
    unsafe fn window_remove_pane(_: *mut window, _: *mut window_pane);
    unsafe fn window_pane_index(_: *mut window_pane, _: *mut u_int) -> ::core::ffi::c_int;
    unsafe fn window_destroy_panes(_: *mut window);
    unsafe fn window_pane_resize(_: *mut window_pane, _: u_int, _: u_int);
    unsafe fn window_pane_reset_mode_all(_: *mut window_pane);
    unsafe fn window_set_fill_cells(_: *mut window);
    unsafe fn layout_init(_: *mut window, _: *mut window_pane);
    unsafe fn layout_free(_: *mut window, _: ::core::ffi::c_int);
    unsafe fn layout_assign_pane(_: *mut layout_cell, _: *mut window_pane, _: ::core::ffi::c_int);
    unsafe fn layout_close_pane(_: *mut window_pane);
    unsafe fn default_window_name(_: *mut window) -> *mut ::core::ffi::c_char;
    unsafe fn session_select(_: *mut session, _: ::core::ffi::c_int) -> ::core::ffi::c_int;
    unsafe fn session_group_synchronize_from(_: *mut session);
    unsafe fn server_redraw_window(_: *mut window);
    unsafe fn server_redraw_window_borders(_: *mut window);
    unsafe fn server_status_window(_: *mut window);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::config::key_string::key_code;
use crate::platform::libc_bindings::{
    __errno_location, chdir, close, fclose, fdopen, fopen, fread, free, fseeko, ftello, fwrite,
    getcwd, malloc, memset, mkstemp, sigfillset, sigprocmask, strerror, unlink,
};
pub use crate::platform::libc_bindings::{
    __off_t, FILE, SEEK_END, SEEK_SET, SIG_BLOCK, SIG_SETMASK, SIGHUP, SIZE_MAX, cc_t, off_t,
    pid_t, sigset_t, size_t, termios, u_int, uint64_t, uintmax_t, winsize,
};
#[derive(Copy, Clone)]
#[repr(C)]
pub struct spawn_editor_state {
    pub path: *mut ::core::ffi::c_char,
    pub pid: pid_t,
    pub cb: spawn_finish_edit_cb,
    pub arg: *mut ::core::ffi::c_void,
}
pub type spawn_finish_edit_cb =
    Option<unsafe extern "C" fn(*mut ::core::ffi::c_char, size_t, *mut ::core::ffi::c_void) -> ()>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct spawn_context {
    pub item: *mut cmdq_item,
    pub s: *mut session,
    pub wl: *mut winlink,
    pub tc: *mut client,
    pub wp0: *mut window_pane,
    pub lc: *mut layout_cell,
    pub name: *const ::core::ffi::c_char,
    pub argv: *mut *mut ::core::ffi::c_char,
    pub argc: ::core::ffi::c_int,
    pub environ: *mut environ,
    pub idx: ::core::ffi::c_int,
    pub cwd: *const ::core::ffi::c_char,
    pub flags: ::core::ffi::c_int,
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{_PATH_BSHELL, _PATH_DEFPATH, _PATH_TMP};
pub const MODE_CURSOR: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const MODE_CRLF: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const PANE_EXITED: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const PANE_STATUSREADY: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const PANE_STATUSDRAWN: ::core::ffi::c_int = 0x400 as ::core::ffi::c_int;
pub const PANE_EMPTY: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const PANE_FLOATOVERZOOM: ::core::ffi::c_int = 0x200000 as ::core::ffi::c_int;
pub const WINDOW_ZOOMED: ::core::ffi::c_int = 0x8 as ::core::ffi::c_int;
pub const WINLINK_BELL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const WINLINK_ACTIVITY: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const WINLINK_SILENCE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const WINLINK_ALERTFLAGS: ::core::ffi::c_int =
    WINLINK_BELL | WINLINK_ACTIVITY | WINLINK_SILENCE;
pub const LAYOUT_CELL_FLOATING: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const SPAWN_KILL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const SPAWN_DETACHED: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const SPAWN_RESPAWN: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const SPAWN_NONOTIFY: ::core::ffi::c_int = 0x10 as ::core::ffi::c_int;
pub const SPAWN_EMPTY: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const SPAWN_ZOOM: ::core::ffi::c_int = 0x80 as ::core::ffi::c_int;
pub const SPAWN_FLOATING: ::core::ffi::c_int = 0x100 as ::core::ffi::c_int;
pub const SPAWN_MODAL: ::core::ffi::c_int = 0x800 as ::core::ffi::c_int;
pub const SPAWN_FLOATOVERZOOM: ::core::ffi::c_int = 0x1000 as ::core::ffi::c_int;

pub(crate) enum RespawnTarget {
    Pane,
    Window,
}

struct OwnedRespawnArgv {
    argc: ::core::ffi::c_int,
    argv: *mut *mut ::core::ffi::c_char,
}

impl Drop for OwnedRespawnArgv {
    fn drop(&mut self) {
        unsafe {
            if !self.argv.is_null() {
                cmd_free_argv(self.argc, self.argv);
            }
        }
    }
}

struct OwnedRespawnEnvironment(*mut environ);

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
            let window = self.model.with_registry(|registry| {
                registry.window_mut(self.window).map(|w| w as *mut window)
            });
            if let Some(window) = window {
                window_remove_ref(
                    window,
                    b"respawn request\0".as_ptr() as *const ::core::ffi::c_char,
                );
            }
            let session = self.model.with_registry(|registry| {
                registry
                    .session_mut(self.session)
                    .map(|s| s as *mut session)
            });
            if let Some(session) = session {
                session_remove_ref(
                    session,
                    b"respawn request\0".as_ptr() as *const ::core::ffi::c_char,
                );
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
    window_index: ::core::ffi::c_int,
    argv: OwnedRespawnArgv,
    environment: OwnedRespawnEnvironment,
    cwd: Option<CString>,
    flags: ::core::ffi::c_int,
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
    let target_session = (*cmdq_get_target(item)).s;
    let mut cwd = format_single(
        core,
        item,
        requested_cwd,
        client,
        target_session,
        ::core::ptr::null_mut(),
        ::core::ptr::null_mut(),
    );
    if *cwd != '/' as ::core::ffi::c_char {
        let mut absolute = ::core::ptr::null_mut();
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

unsafe fn respawn_snapshot_client_path(environment: *mut environ, item: *mut cmdq_item) {
    let client = cmdq_get_client(item);
    if client.is_null() || !(*client).session.is_null() {
        return;
    }
    let Some(entry) = environment::find_entry(
        (*client).environ,
        b"PATH\0".as_ptr() as *const ::core::ffi::c_char,
    ) else {
        return;
    };
    let value = match entry.value() {
        EnvironmentValue::Cleared => ::core::ptr::null(),
        EnvironmentValue::Value(value) => value,
    };
    environment::set_value(
        environment,
        b"PATH\0".as_ptr() as *const ::core::ffi::c_char,
        value,
        false,
    );
}

pub(crate) unsafe fn prepare_respawn_request(
    item: *mut cmdq_item,
    session: *mut session,
    winlink: *mut winlink,
    target_pane: *mut window_pane,
    argc: ::core::ffi::c_int,
    argv: *mut *mut ::core::ffi::c_char,
    environment: *mut environ,
    requested_cwd: *const ::core::ffi::c_char,
    flags: ::core::ffi::c_int,
    target: RespawnTarget,
) -> Result<OwnedRespawnRequest, *mut ::core::ffi::c_char> {
    let window = (*winlink).window;
    let pane = match target {
        RespawnTarget::Pane => {
            let pane = target_pane;
            if (*pane).fd != -1 && flags & SPAWN_KILL == 0 {
                let mut index = 0;
                let mut cause = ::core::ptr::null_mut();
                window_pane_index(pane, &raw mut index);
                xasprintf(
                    &raw mut cause,
                    b"pane %s:%d.%u still active\0".as_ptr() as *const ::core::ffi::c_char,
                    (*session).name,
                    (*winlink).idx,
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
                let mut pane = (*window).panes.tqh_first;
                while !pane.is_null() {
                    if (*pane).fd != -1 {
                        let mut cause = ::core::ptr::null_mut();
                        xasprintf(
                            &raw mut cause,
                            b"window %s:%d still active\0".as_ptr() as *const ::core::ffi::c_char,
                            (*session).name,
                            (*winlink).idx,
                        );
                        return Err(cause);
                    }
                    pane = (*pane).entry.tqe_next;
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
    session_add_ref(
        session,
        b"respawn request\0".as_ptr() as *const ::core::ffi::c_char,
    );
    window_add_ref(
        window,
        b"respawn request\0".as_ptr() as *const ::core::ffi::c_char,
    );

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
        window_index: (*winlink).idx,
        argv: OwnedRespawnArgv { argc, argv },
        environment: OwnedRespawnEnvironment(environment),
        cwd,
        flags,
    };
    Ok(request)
}

unsafe fn respawn_target_pointers(
    request: &OwnedRespawnRequest,
) -> Option<(*mut session, *mut winlink, *mut window_pane)> {
    let model = request.pins.model;
    let (session, window, pane) = model.with_registry(|registry| {
        let session = registry.session_mut(request.session)? as *mut session;
        let window = registry.window_mut(request.window)? as *mut window;
        let pane = match request.pane {
            Some(key) => registry.pane_mut(key)? as *mut window_pane,
            None => ::core::ptr::null_mut(),
        };
        Some((session, window, pane))
    })?;
    let winlink = winlink_find_by_index(&raw mut (*session).windows, request.window_index);
    if winlink.is_null()
        || (*winlink).window_key != Some(request.window)
        || (*winlink).window != window
    {
        return None;
    }
    Some((session, winlink, pane))
}

unsafe fn run_respawn_request(request: &OwnedRespawnRequest) -> cmd_retval {
    let item = request.item;
    let mut retval = cmd_retval::CMD_RETURN_ERROR;
    let mut cause = ::core::ptr::null_mut();

    if let Some((session, winlink, pane)) = respawn_target_pointers(&request) {
        let mut context = spawn_context {
            item: ::core::ptr::null_mut(),
            s: session,
            wl: winlink,
            tc: ::core::ptr::null_mut(),
            wp0: pane,
            lc: ::core::ptr::null_mut(),
            name: ::core::ptr::null(),
            argv: request.argv.argv,
            argc: request.argv.argc,
            environ: request.environment.0,
            idx: -1,
            cwd: request
                .cwd
                .as_ref()
                .map_or(::core::ptr::null(), |cwd| cwd.as_ptr()),
            flags: request.flags,
        };
        let succeeded = if request.pane.is_some() {
            let spawned = spawn_pane(&raw mut context, &raw mut cause);
            if !spawned.is_null() {
                (*spawned).flags |= 0x1;
                server_redraw_window_borders((*spawned).window);
                server_status_window((*spawned).window);
                true
            } else {
                false
            }
        } else {
            let spawned = spawn_window(&raw mut context, &raw mut cause);
            if !spawned.is_null() {
                server_redraw_window((*spawned).window);
                true
            } else {
                false
            }
        };
        if succeeded {
            retval = cmd_retval::CMD_RETURN_NORMAL;
        }
    } else {
        cause = xstrdup(b"target no longer exists\0".as_ptr() as *const ::core::ffi::c_char);
    }

    if retval.0 == cmd_retval::CMD_RETURN_ERROR.0 {
        let respawning_pane = request.pane.is_some();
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

pub(crate) unsafe fn commit_respawn_request_now(request: OwnedRespawnRequest) -> cmd_retval {
    let retval = run_respawn_request(&request);
    drop(request);
    retval
}

pub(crate) unsafe fn commit_respawn_request(
    request: OwnedRespawnRequest,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    let retval = run_respawn_request(&request);
    drop(request);
    cmdq_complete_pending(item, retval, io)
}

pub(crate) unsafe fn cancel_respawn_request(
    request: OwnedRespawnRequest,
    io: &mut IoContext<'_>,
) -> bool {
    let item = request.item;
    let respawning_pane = request.pane.is_some();
    cmdq_error_fmt(item, |message| {
        message.bytes(if respawning_pane {
            b"respawn pane failed: target no longer exists".as_slice()
        } else {
            b"respawn window failed: target no longer exists".as_slice()
        });
    });
    drop(request);
    cmdq_complete_pending(item, cmd_retval::CMD_RETURN_ERROR, io)
}

unsafe extern "C" fn spawn_log(mut from: *const ::core::ffi::c_char, mut sc: *mut spawn_context) {
    let mut s: *mut session = (*sc).s;
    let mut wl: *mut winlink = (*sc).wl;
    let mut wp0: *mut window_pane = (*sc).wp0;
    let mut name: *const ::core::ffi::c_char = if (*sc).name.is_null() {
        b"none\0".as_ptr() as *const ::core::ffi::c_char
    } else {
        (*sc).name
    };
    let mut tmp: [::core::ffi::c_char; 128] = [0; 128];
    log_debug(
        b"%s: name=%s, flags=%#x\0".as_ptr() as *const ::core::ffi::c_char,
        from,
        name,
        (*sc).flags,
    );
    if !wl.is_null() && !wp0.is_null() {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=%d wp0=%%%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*wl).idx,
            (*wp0).id.get(),
        );
    } else if !wl.is_null() {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=%d wp0=none\0".as_ptr() as *const ::core::ffi::c_char,
            (*wl).idx,
        );
    } else if !wp0.is_null() {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=none wp0=%%%u\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp0).id.get(),
        );
    } else {
        xsnprintf(
            &raw mut tmp as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 128]>(),
            b"wl=none wp0=none\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    log_debug(
        b"%s: s=$%u %s idx=%d\0".as_ptr() as *const ::core::ffi::c_char,
        from,
        (*s).id.get(),
        &raw mut tmp as *mut ::core::ffi::c_char,
        (*sc).idx,
    );
}
unsafe extern "C" fn spawn_fire_pane_created(mut sc: *mut spawn_context, mut wp: *mut window_pane) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    let mut cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cwd: *const ::core::ffi::c_char = (*wp).cwd;
    ep = event_payload_create();
    cmd_find_from_winlink_pane(&raw mut fs, (*sc).wl, wp, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_session(
        ep,
        b"session\0".as_ptr() as *const ::core::ffi::c_char,
        (*sc).s,
    );
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).window,
    );
    event_payload_set_int(
        ep,
        b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
        (*(*sc).wl).idx,
    );
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    if (*wp).argc != 0 as ::core::ffi::c_int {
        cmd = cmd_stringify_argv((*wp).argc, (*wp).argv);
    }
    if !cmd.is_null() && *cmd as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
        event_payload_set_string(
            ep,
            b"pane_command\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            cmd,
        );
    } else if !(*wp).shell.is_null() {
        event_payload_set_string(
            ep,
            b"pane_command\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            (*wp).shell,
        );
    }
    free(cmd as *mut ::core::ffi::c_void);
    if !cwd.is_null() {
        event_payload_set_string(
            ep,
            b"pane_current_path\0".as_ptr() as *const ::core::ffi::c_char,
            b"%s\0".as_ptr() as *const ::core::ffi::c_char,
            cwd,
        );
    }
    if (*sc).flags & SPAWN_EMPTY != 0 {
        event_payload_set_int(
            ep,
            b"created_empty\0".as_ptr() as *const ::core::ffi::c_char,
            1 as ::core::ffi::c_int,
        );
    } else {
        event_payload_set_int(
            ep,
            b"created_empty\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
        );
    }
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        event_payload_set_int(
            ep,
            b"created_respawn\0".as_ptr() as *const ::core::ffi::c_char,
            1 as ::core::ffi::c_int,
        );
    } else {
        event_payload_set_int(
            ep,
            b"created_respawn\0".as_ptr() as *const ::core::ffi::c_char,
            0 as ::core::ffi::c_int,
        );
    }
    events_fire(b"pane-created\0".as_ptr() as *const ::core::ffi::c_char, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_window(
    mut sc: *mut spawn_context,
    mut cause: *mut *mut ::core::ffi::c_char,
) -> *mut winlink {
    let mut s: *mut session = (*sc).s;
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut idx: ::core::ffi::c_int = (*sc).idx;
    let mut sx: u_int = 0;
    let mut sy: u_int = 0;
    let mut xpixel: u_int = 0;
    let mut ypixel: u_int = 0;
    spawn_log(b"spawn_window\0".as_ptr() as *const ::core::ffi::c_char, sc);
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        w = (*(*sc).wl).window;
        if !(*sc).flags & SPAWN_KILL != 0 {
            wp = (*w).panes.tqh_first;
            while !wp.is_null() {
                if (*wp).fd != -1 as ::core::ffi::c_int {
                    break;
                }
                wp = (*wp).entry.tqe_next;
            }
            if !wp.is_null() {
                xasprintf(
                    cause,
                    b"window %s:%d still active\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name,
                    (*(*sc).wl).idx,
                );
                return ::core::ptr::null_mut::<winlink>();
            }
        }
        wp = (*w).panes.tqh_first;
        while !wp.is_null() {
            if !(*wp).endpoint.get().is_null() || !(*wp).pipe_endpoint.get().is_null() {
                xasprintf(
                    cause,
                    b"window %s:%d close pending\0".as_ptr() as *const ::core::ffi::c_char,
                    (*s).name,
                    (*(*sc).wl).idx,
                );
                return ::core::ptr::null_mut::<winlink>();
            }
            wp = (*wp).entry.tqe_next;
        }
        (*sc).wp0 = (*w).panes.tqh_first;
        if !(*(*sc).wp0).entry.tqe_next.is_null() {
            (*(*(*sc).wp0).entry.tqe_next).entry.tqe_prev = (*(*sc).wp0).entry.tqe_prev;
        } else {
            (*w).panes.tqh_last = (*(*sc).wp0).entry.tqe_prev;
        }
        *(*(*sc).wp0).entry.tqe_prev = (*(*sc).wp0).entry.tqe_next;
        layout_free(w, 0 as ::core::ffi::c_int);
        window_destroy_panes(w);
        (*(*sc).wp0).entry.tqe_next = (*w).panes.tqh_first;
        if !(*(*sc).wp0).entry.tqe_next.is_null() {
            (*(*w).panes.tqh_first).entry.tqe_prev = &raw mut (*(*sc).wp0).entry.tqe_next;
        } else {
            (*w).panes.tqh_last = &raw mut (*(*sc).wp0).entry.tqe_next;
        }
        (*w).panes.tqh_first = (*sc).wp0;
        (*(*sc).wp0).entry.tqe_prev = &raw mut (*w).panes.tqh_first;
        window_pane_resize((*sc).wp0, (*w).sx, (*w).sy);
        layout_init(w, (*sc).wp0);
        (*w).active = ::core::ptr::null_mut::<window_pane>();
        window_set_active_pane(w, (*sc).wp0, 0 as ::core::ffi::c_int);
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 && idx != -1 as ::core::ffi::c_int {
        wl = winlink_find_by_index(&raw mut (*s).windows, idx);
        if !wl.is_null() && !(*sc).flags & SPAWN_KILL != 0 {
            xasprintf(
                cause,
                b"index %d in use\0".as_ptr() as *const ::core::ffi::c_char,
                idx,
            );
            return ::core::ptr::null_mut::<winlink>();
        }
        if !wl.is_null() {
            (*wl).flags &= !WINLINK_ALERTFLAGS;
            events_fire_winlink(
                b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char,
                wl,
            );
            winlink_stack_remove(&raw mut (*s).lastw, wl);
            winlink_remove(&raw mut (*s).windows, wl);
            if (*s).curw == wl {
                (*s).curw = ::core::ptr::null_mut::<winlink>();
                (*sc).flags &= !SPAWN_DETACHED;
            }
        }
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        if idx == -1 as ::core::ffi::c_int {
            idx = (-1 as ::core::ffi::c_longlong
                - options_get_number(
                    (*s).options,
                    b"base-index\0".as_ptr() as *const ::core::ffi::c_char,
                )) as ::core::ffi::c_int;
        }
        (*sc).wl = winlink_add(&raw mut (*s).windows, idx);
        if (*sc).wl.is_null() {
            xasprintf(
                cause,
                b"couldn't add window %d\0".as_ptr() as *const ::core::ffi::c_char,
                idx,
            );
            return ::core::ptr::null_mut::<winlink>();
        }
        default_window_size(
            (*sc).tc,
            s,
            ::core::ptr::null_mut::<window>(),
            &raw mut sx,
            &raw mut sy,
            &raw mut xpixel,
            &raw mut ypixel,
            -1 as ::core::ffi::c_int,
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
            xasprintf(
                cause,
                b"couldn't create window %d\0".as_ptr() as *const ::core::ffi::c_char,
                idx,
            );
            return ::core::ptr::null_mut::<winlink>();
        }
        if (*s).curw.is_null() {
            (*s).curw = (*sc).wl;
        }
        (*(*sc).wl).session = s as *mut session;
        (*w).latest = (*sc).tc as *mut ::core::ffi::c_void;
        winlink_set_window((*sc).wl, w);
    } else {
        w = ::core::ptr::null_mut::<window>();
    }
    (*sc).flags |= SPAWN_NONOTIFY;
    wp = spawn_pane(sc, cause);
    if wp.is_null() {
        if !(*sc).flags & SPAWN_RESPAWN != 0 {
            winlink_remove(&raw mut (*s).windows, (*sc).wl);
        }
        return ::core::ptr::null_mut::<winlink>();
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        free((*w).name as *mut ::core::ffi::c_void);
        if (*sc).name.is_null() {
            (*w).name = default_window_name(w);
        } else {
            (*w).name = xstrdup((*sc).name);
            options_set_number(
                (*w).options,
                b"automatic-rename\0".as_ptr() as *const ::core::ffi::c_char,
                0 as ::core::ffi::c_longlong,
            );
        }
        window_set_fill_cells(w);
    }
    if !(*sc).flags & SPAWN_DETACHED != 0 {
        session_select(s, (*(*sc).wl).idx);
    }
    if !(*sc).flags & SPAWN_RESPAWN != 0 {
        events_fire_window(
            b"window-created\0".as_ptr() as *const ::core::ffi::c_char,
            w,
        );
        events_fire_winlink(
            b"window-linked\0".as_ptr() as *const ::core::ffi::c_char,
            (*sc).wl,
        );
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
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut r#loop: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = (*sc).s;
    let mut ts: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window = (*(*sc).wl).window;
    let mut new_wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut child: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut argv: *mut *mut ::core::ffi::c_char =
        ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cwd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut new_cwd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut path: [::core::ffi::c_char; 4096] = [0; 4096];
    let mut cmd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut tmp: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut home: *const ::core::ffi::c_char = find_home();
    let mut actual_cwd: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut argc: ::core::ffi::c_int = 0;
    let mut idx: u_int = 0;
    let mut hlimit: u_int = 0;
    let mut ws: winsize = winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let mut set: sigset_t = sigset_t { __val: [0; 16] };
    let mut oldset: sigset_t = sigset_t { __val: [0; 16] };
    if !item.is_null() {
        ts = (*cmdq_get_target(item)).s;
        c = cmdq_get_client(item);
    } else {
        ts = s;
        c = (*sc).tc;
    }
    spawn_log(b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char, sc);
    if (*sc).flags & SPAWN_MODAL != 0 {
        if !(*sc).flags & SPAWN_FLOATING != 0 {
            xasprintf(
                cause,
                b"modal pane must be floating\0".as_ptr() as *const ::core::ffi::c_char,
            );
            return ::core::ptr::null_mut::<window_pane>();
        }
        if !(*w).modal.is_null() {
            xasprintf(
                cause,
                b"window already has a modal pane\0".as_ptr() as *const ::core::ffi::c_char,
            );
            return ::core::ptr::null_mut::<window_pane>();
        }
    }
    if !(*sc).cwd.is_null() {
        if !item.is_null() {
            cwd = format_single(
                (*w).model.expect("spawn window missing model handle"),
                item,
                (*sc).cwd,
                c,
                ts,
                ::core::ptr::null_mut::<winlink>(),
                ::core::ptr::null_mut::<window_pane>(),
            );
        } else {
            cwd = xstrdup((*sc).cwd);
        }
        if *cwd as ::core::ffi::c_int != '/' as ::core::ffi::c_int {
            xasprintf(
                &raw mut new_cwd,
                b"%s%s%s\0".as_ptr() as *const ::core::ffi::c_char,
                server_client_get_cwd(c, ts),
                if *cwd as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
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
        cwd = ::core::ptr::null_mut::<::core::ffi::c_char>();
    }
    hlimit = options_get_number(
        (*s).options,
        b"history-limit\0".as_ptr() as *const ::core::ffi::c_char,
    ) as u_int;
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        if (*(*sc).wp0).fd != -1 as ::core::ffi::c_int && !(*sc).flags & SPAWN_KILL != 0 {
            window_pane_index((*sc).wp0, &raw mut idx);
            xasprintf(
                cause,
                b"pane %s:%d.%u still active\0".as_ptr() as *const ::core::ffi::c_char,
                (*s).name,
                (*(*sc).wl).idx,
                idx,
            );
            free(cwd as *mut ::core::ffi::c_void);
            return ::core::ptr::null_mut::<window_pane>();
        }
        if !(*(*sc).wp0).endpoint.get().is_null() || !(*(*sc).wp0).pipe_endpoint.get().is_null() {
            xasprintf(
                cause,
                b"pane %s:%d.%u close pending\0".as_ptr() as *const ::core::ffi::c_char,
                (*s).name,
                (*(*sc).wl).idx,
                idx,
            );
            free(cwd as *mut ::core::ffi::c_void);
            return ::core::ptr::null_mut::<window_pane>();
        }
        window_pane_reset_mode_all((*sc).wp0);
        screen_reinit(&raw mut (*(*sc).wp0).base, 0 as ::core::ffi::c_int);
        if !(*(*sc).wp0).ictx.is_null() {
            input_free((*(*sc).wp0).ictx);
            (*(*sc).wp0).ictx = ::core::ptr::null_mut::<input_ctx>();
        }
        (*(*sc).wp0).offset.used = 0 as size_t;
        (*(*sc).wp0).base_offset = 0 as size_t;
        (*(*sc).wp0).pipe_offset.used = 0 as size_t;
        r#loop = server_clients.tqh_first;
        while !r#loop.is_null() {
            if (*r#loop).flags & CLIENT_CONTROL as uint64_t != 0 {
                control_reset_pane(r#loop, (*sc).wp0);
            }
            r#loop = (*r#loop).entry.tqe_next;
        }
        new_wp = (*sc).wp0;
        (*new_wp).flags &= !(PANE_STATUSREADY | PANE_STATUSDRAWN);
    } else {
        if (*sc).lc.is_null() {
            new_wp = window_add_pane(
                w,
                ::core::ptr::null_mut::<window_pane>(),
                hlimit,
                (*sc).flags,
            );
            layout_init(w, new_wp);
        } else {
            new_wp = window_add_pane(w, (*sc).wp0, hlimit, (*sc).flags);
            if (*sc).flags & SPAWN_ZOOM != 0 {
                layout_assign_pane((*sc).lc, new_wp, 1 as ::core::ffi::c_int);
            } else {
                layout_assign_pane((*sc).lc, new_wp, 0 as ::core::ffi::c_int);
            }
        }
        if (*sc).flags & SPAWN_FLOATING != 0 {
            (*(*new_wp).layout_cell).flags |= LAYOUT_CELL_FLOATING;
        }
        if (*sc).flags & SPAWN_FLOATOVERZOOM != 0 {
            (*new_wp).flags |= PANE_FLOATOVERZOOM;
        }
        if (*w).flags & WINDOW_ZOOMED != 0 {
            (*new_wp).saved_layout_cell = (*new_wp).layout_cell as *mut layout_cell;
        }
    }
    if (*sc).argc == 0 as ::core::ffi::c_int && !(*sc).flags & SPAWN_RESPAWN != 0 {
        cmd = options_get_string(
            (*s).options,
            b"default-command\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if !cmd.is_null() && *cmd as ::core::ffi::c_int != '\0' as ::core::ffi::c_int {
            argc = 1 as ::core::ffi::c_int;
            argv = &raw mut cmd as *mut *mut ::core::ffi::c_char;
        } else {
            argc = 0 as ::core::ffi::c_int;
            argv = ::core::ptr::null_mut::<*mut ::core::ffi::c_char>();
        }
    } else {
        argc = (*sc).argc;
        argv = (*sc).argv;
    }
    if !cwd.is_null() {
        free((*new_wp).cwd as *mut ::core::ffi::c_void);
        (*new_wp).cwd = cwd;
    }
    if argc > 0 as ::core::ffi::c_int {
        cmd_free_argv((*new_wp).argc, (*new_wp).argv);
        (*new_wp).argc = argc;
        (*new_wp).argv = cmd_copy_argv(argc, argv);
    }
    child = environ_for_session(s, 0 as ::core::ffi::c_int);
    if !(*sc).environ.is_null() {
        environment::environ_copy((*sc).environ, child);
    }
    environment::environ_set(
        child,
        b"TMUX_PANE\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_int,
        |formatted| write!(formatted, "%{}", (*new_wp).id.get()),
    );
    if !c.is_null() && (*c).session.is_null() {
        if let Some(ee) = environment::find_entry(
            (*c).environ,
            b"PATH\0".as_ptr() as *const ::core::ffi::c_char,
        ) {
            let value = match ee.value() {
                EnvironmentValue::Cleared => ::core::ptr::null(),
                EnvironmentValue::Value(value) => value,
            };
            environment::set_value(
                child,
                b"PATH\0".as_ptr() as *const ::core::ffi::c_char,
                value,
                false,
            );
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
        tmp = options_get_string(
            (*s).options,
            b"default-shell\0".as_ptr() as *const ::core::ffi::c_char,
        );
        if checkshell(tmp) == 0 {
            tmp = _PATH_BSHELL.as_ptr();
        }
        free((*new_wp).shell as *mut ::core::ffi::c_void);
        (*new_wp).shell = xstrdup(tmp);
    }
    environment::set_value(
        child,
        b"SHELL\0".as_ptr() as *const ::core::ffi::c_char,
        (*new_wp).shell,
        false,
    );
    log_debug(
        b"%s: shell=%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char,
        (*new_wp).shell,
    );
    if (*new_wp).argc != 0 as ::core::ffi::c_int {
        cp = cmd_stringify_argv((*new_wp).argc, (*new_wp).argv);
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
        (*new_wp).cwd,
    );
    cmd_log_argv(
        (*new_wp).argc,
        (*new_wp).argv,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        b"spawn_pane\0".as_ptr() as *const ::core::ffi::c_char,
    );
    environment::environ_log(child, c"spawn_pane: environment ");
    memset(
        &raw mut ws as *mut ::core::ffi::c_void,
        0 as ::core::ffi::c_int,
        ::core::mem::size_of::<winsize>(),
    );
    ws.ws_col = (*(*new_wp).base.grid).sx as ::core::ffi::c_ushort;
    ws.ws_row = (*(*new_wp).base.grid).sy as ::core::ffi::c_ushort;
    ws.ws_xpixel = (*w).xpixel.wrapping_mul(ws.ws_col as u_int) as ::core::ffi::c_ushort;
    ws.ws_ypixel = (*w).ypixel.wrapping_mul(ws.ws_row as u_int) as ::core::ffi::c_ushort;
    sigfillset(&raw mut set);
    sigprocmask(SIG_BLOCK, &raw mut set, &raw mut oldset);
    if (*sc).flags & SPAWN_EMPTY != 0 {
        (*new_wp).flags |= PANE_EMPTY;
        (*new_wp).base.mode &= !MODE_CURSOR;
        (*new_wp).base.mode |= MODE_CRLF;
    } else {
        (*new_wp).flags &= !PANE_EMPTY;
        let prepared_environment = PreparedEnvironment::prepare(child).ok();
        let prepared_argv0 = if (*new_wp).argc == 0 {
            PreparedShellArgv0::prepare((*new_wp).shell, true).ok()
        } else if (*new_wp).argc == 1 {
            PreparedShellArgv0::prepare((*new_wp).shell, false).ok()
        } else {
            None
        };
        let argv0_view = if (*new_wp).argc == 0 || (*new_wp).argc == 1 {
            prepared_argv0
                .as_ref()
                .map(PreparedShellArgv0::child_view)
                .unwrap_or_else(|| ChildCString::failed((*new_wp).shell))
        } else {
            ChildCString::borrowed(::core::ptr::null())
        };
        let command = if (*new_wp).argc == 1 {
            *(*new_wp).argv
        } else {
            ::core::ptr::null_mut()
        };
        let mut shell_argv = [
            argv0_view.pointer().cast_mut(),
            c"-c".as_ptr().cast_mut(),
            command,
        ];
        let prepared_argv = if (*new_wp).argc == 0 {
            PreparedArgv::prepare(1, shell_argv.as_mut_ptr()).ok()
        } else if (*new_wp).argc == 1 {
            PreparedArgv::prepare(
                shell_argv.len() as ::core::ffi::c_int,
                shell_argv.as_mut_ptr(),
            )
            .ok()
        } else {
            PreparedArgv::prepare((*new_wp).argc, (*new_wp).argv).ok()
        };
        let argv_view = prepared_argv
            .as_ref()
            .map(PreparedArgv::child_view)
            .unwrap_or_else(ChildArgv::failed);
        let session_cc = if (*s).tio.is_null() {
            None
        } else {
            Some((*(*s).tio).c_cc)
        };
        let key = options_get_number(
            global_options,
            b"backspace\0".as_ptr() as *const ::core::ffi::c_char,
        ) as key_code;
        let backspace = if key >= 0x7f as key_code {
            0x7f as cc_t
        } else {
            key as cc_t
        };
        let signal_state = ExecSignalState::prepare(oldset);
        if !getcwd(
            &raw mut path as *mut ::core::ffi::c_char,
            ::core::mem::size_of::<[::core::ffi::c_char; 4096]>(),
        )
        .is_null()
        {
            if chdir((*new_wp).cwd) == 0 as ::core::ffi::c_int {
                actual_cwd = (*new_wp).cwd;
            } else if !home.is_null() && chdir(home) == 0 as ::core::ffi::c_int {
                actual_cwd = home;
            } else if chdir(b"/\0".as_ptr() as *const ::core::ffi::c_char)
                == 0 as ::core::ffi::c_int
            {
                actual_cwd = b"/\0".as_ptr() as *const ::core::ffi::c_char;
            }
        }
        let prepared_environment_variant = prepared_environment.as_ref().and_then(|environment| {
            let pwd = if actual_cwd.is_null() {
                PwdMode::Preserve
            } else {
                PwdMode::Set(actual_cwd)
            };
            environment.variant(pwd).ok()
        });
        let environment_view = prepared_environment_variant
            .as_ref()
            .map(|environment| environment.child_view())
            .unwrap_or_else(ChildEnvp::failed);
        let exec_program = if (*new_wp).argc == 0 || (*new_wp).argc == 1 {
            Some(CStr::from_ptr((*new_wp).shell))
        } else if argv_view.prep_failed()
            || argv_view.pointers().is_null()
            || (*argv_view.pointers()).is_null()
        {
            None
        } else {
            Some(CStr::from_ptr(*argv_view.pointers()))
        };
        let prepared_path = exec_program
            .and_then(|program| PreparedExec::prepare_path_for(program, environment_view).ok());
        let shell_fallback = CStr::from_ptr(_PATH_BSHELL.as_ptr());
        let prepared_exec = prepared_path.as_ref().and_then(|path| {
            PreparedExec::prepare(argv_view, environment_view, path, shell_fallback).ok()
        });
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
        (*new_wp).pid = fdforkpty(
            ptm_fd,
            &raw mut (*new_wp).fd,
            &raw mut (*new_wp).tty as *mut ::core::ffi::c_char,
            ::core::ptr::null_mut::<termios>(),
            &raw mut ws,
        );
        if (*new_wp).pid == -1 as ::core::ffi::c_int {
            let spawn_error = *__errno_location();
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PANE,
                -1,
                spawn_error,
            ));
            xasprintf(
                cause,
                b"fork failed: %s\0".as_ptr() as *const ::core::ffi::c_char,
                strerror(spawn_error),
            );
            (*new_wp).fd = -1 as ::core::ffi::c_int;
            if !(*sc).flags & SPAWN_RESPAWN != 0 {
                server_client_remove_pane(new_wp);
                layout_close_pane(new_wp);
                window_remove_pane(w, new_wp);
            }
            sigprocmask(
                SIG_SETMASK,
                &raw mut oldset,
                ::core::ptr::null_mut::<sigset_t>(),
            );
            environment::environ_free(child);
            return ::core::ptr::null_mut::<window_pane>();
        }
        if (*new_wp).pid != 0 as ::core::ffi::c_int {
            #[cfg(feature = "usdt-probes")]
            crate::runtime::trace::probes::spawn__parent!(|| (
                crate::runtime::trace::SPAWN_PANE,
                (*new_wp).pid,
                0,
            ));
            if !actual_cwd.is_null()
                && chdir(&raw mut path as *mut ::core::ffi::c_char) != 0 as ::core::ffi::c_int
                && (home.is_null() || chdir(home) != 0 as ::core::ffi::c_int)
            {
                chdir(b"/\0".as_ptr() as *const ::core::ffi::c_char);
            }
        } else {
            pane_child_exec(&pane_spawn_data);
        }
    }
    (*new_wp).flags &= !PANE_EXITED;
    sigprocmask(
        SIG_SETMASK,
        &raw mut oldset,
        ::core::ptr::null_mut::<sigset_t>(),
    );
    window_pane_set_event(new_wp);
    environment::environ_free(child);
    spawn_fire_pane_created(sc, new_wp);
    if (*sc).flags & SPAWN_RESPAWN != 0 {
        return new_wp;
    }
    if (*sc).flags & SPAWN_MODAL != 0 {
        (*w).modal_last = (*w).active;
        (*w).modal = new_wp;
        window_redraw_active_switch(w, new_wp);
        if (*sc).flags & SPAWN_NONOTIFY != 0 {
            window_set_active_pane(w, new_wp, 0 as ::core::ffi::c_int);
        } else {
            window_set_active_pane(w, new_wp, 1 as ::core::ffi::c_int);
        }
    } else if (!(*sc).flags & SPAWN_DETACHED != 0 || (*w).active.is_null()) && (*w).modal.is_null()
    {
        if (*sc).flags & SPAWN_NONOTIFY != 0 {
            window_set_active_pane(w, new_wp, 0 as ::core::ffi::c_int);
        } else {
            window_set_active_pane(w, new_wp, 1 as ::core::ffi::c_int);
        }
    }
    if !(*sc).flags & SPAWN_NONOTIFY != 0 {
        events_fire_window(
            b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
            w,
        );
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
pub unsafe extern "C" fn spawn_get_editor_pid(mut es: *mut spawn_editor_state) -> pid_t {
    if es.is_null() {
        return -1 as pid_t;
    }
    return (*es).pid;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_editor_finish(mut wp: *mut window_pane) {
    let mut es: *mut spawn_editor_state = (*wp).editor;
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut buf: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut len: off_t = 0 as off_t;
    let mut status: ::core::ffi::c_int = 128 as ::core::ffi::c_int + SIGHUP;
    if es.is_null() {
        return;
    }
    (*wp).editor = ::core::ptr::null_mut::<spawn_editor_state>();
    if (*wp).flags & PANE_STATUSREADY != 0 {
        if (*wp).status & 0x7f as ::core::ffi::c_int == 0 as ::core::ffi::c_int {
            status = ((*wp).status & 0xff00 as ::core::ffi::c_int) >> 8 as ::core::ffi::c_int;
        } else if (((*wp).status & 0x7f as ::core::ffi::c_int) + 1 as ::core::ffi::c_int)
            as ::core::ffi::c_schar as ::core::ffi::c_int
            >> 1 as ::core::ffi::c_int
            > 0 as ::core::ffi::c_int
        {
            status = ((*wp).status & 0x7f as ::core::ffi::c_int) + 128 as ::core::ffi::c_int;
        }
    }
    if (*es).cb.is_none() {
        spawn_editor_free(es);
        return;
    }
    if status != 0 as ::core::ffi::c_int {
        (*es).cb.expect("non-null function pointer")(
            ::core::ptr::null_mut::<::core::ffi::c_char>(),
            0 as size_t,
            (*es).arg,
        );
        spawn_editor_free(es);
        return;
    }
    f = fopen((*es).path, b"r\0".as_ptr() as *const ::core::ffi::c_char);
    if !f.is_null() {
        if fseeko(f, 0 as __off_t, SEEK_END) == 0 as ::core::ffi::c_int {
            len = ftello(f) as off_t;
            if len > 0 as off_t && len as uintmax_t <= SIZE_MAX as uintmax_t {
                if fseeko(f, 0 as __off_t, SEEK_SET) == 0 as ::core::ffi::c_int {
                    buf = malloc(len as size_t) as *mut ::core::ffi::c_char;
                    if !buf.is_null()
                        && fread(
                            buf as *mut ::core::ffi::c_void,
                            len as size_t,
                            1 as size_t,
                            f,
                        ) != 1usize
                    {
                        free(buf as *mut ::core::ffi::c_void);
                        buf = ::core::ptr::null_mut::<::core::ffi::c_char>();
                        len = 0 as off_t;
                    }
                }
            } else {
                len = 0 as off_t;
            }
        }
        fclose(f);
    }
    (*es).cb.expect("non-null function pointer")(buf, len as size_t, (*es).arg);
    spawn_editor_free(es);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn spawn_editor(
    mut c: *mut client,
    mut buf: *const ::core::ffi::c_char,
    mut len: size_t,
    mut cb: spawn_finish_edit_cb,
    mut arg: *mut ::core::ffi::c_void,
) -> *mut spawn_editor_state {
    let mut es: *mut spawn_editor_state = ::core::ptr::null_mut::<spawn_editor_state>();
    let mut sc: spawn_context = spawn_context {
        item: ::core::ptr::null_mut::<cmdq_item>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        tc: ::core::ptr::null_mut::<client>(),
        wp0: ::core::ptr::null_mut::<window_pane>(),
        lc: ::core::ptr::null_mut::<layout_cell>(),
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        argv: ::core::ptr::null_mut::<*mut ::core::ffi::c_char>(),
        argc: 0,
        environ: ::core::ptr::null_mut::<environ>(),
        idx: 0,
        cwd: ::core::ptr::null::<::core::ffi::c_char>(),
        flags: 0,
    };
    let mut s: *mut session = (*c).session;
    let mut wl: *mut winlink = (*s).curw;
    let mut w: *mut window = (*wl).window;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut lc: *mut layout_cell = ::core::ptr::null_mut::<layout_cell>();
    let mut lg: layout_geometry = layout_geometry {
        sx: 0,
        sy: 0,
        xoff: 0,
        yoff: 0,
    };
    let mut env: *mut environ = ::core::ptr::null_mut::<environ>();
    let mut f: *mut FILE = ::core::ptr::null_mut::<FILE>();
    let mut cmd: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut cause: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut path: [::core::ffi::c_char; 19] =
        ::core::mem::transmute::<[u8; 19], [::core::ffi::c_char; 19]>(*b"/tmp/tmux.XXXXXXXX\0");
    let mut editor: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut fd: ::core::ffi::c_int = 0;
    if !(*w).modal.is_null() {
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
    editor = options_get_string(
        global_options,
        b"editor\0".as_ptr() as *const ::core::ffi::c_char,
    );
    fd = mkstemp(&raw mut path as *mut ::core::ffi::c_char);
    if fd == -1 as ::core::ffi::c_int {
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
    f = fdopen(fd, b"w\0".as_ptr() as *const ::core::ffi::c_char);
    if f.is_null() {
        close(fd);
        unlink(&raw mut path as *mut ::core::ffi::c_char);
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
    if fwrite(buf as *const ::core::ffi::c_void, len, 1 as size_t, f) != 1usize {
        fclose(f);
        unlink(&raw mut path as *mut ::core::ffi::c_char);
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
    fclose(f);
    es = xcalloc(1 as size_t, ::core::mem::size_of::<spawn_editor_state>())
        as *mut spawn_editor_state;
    (*es).path = xstrdup(&raw mut path as *mut ::core::ffi::c_char);
    (*es).cb = cb;
    (*es).arg = arg;
    lg.sx = (*w).sx.wrapping_mul(9 as u_int).wrapping_div(10 as u_int);
    lg.sy = (*w).sy.wrapping_mul(9 as u_int).wrapping_div(10 as u_int);
    lg.xoff = (*w)
        .sx
        .wrapping_div(2 as u_int)
        .wrapping_sub(lg.sx.wrapping_div(2 as u_int)) as ::core::ffi::c_int;
    lg.yoff = (*w)
        .sy
        .wrapping_div(2 as u_int)
        .wrapping_sub(lg.sy.wrapping_div(2 as u_int)) as ::core::ffi::c_int;
    window_push_zoom(w, 0 as ::core::ffi::c_int, 1 as ::core::ffi::c_int);
    lc = layout_floating_pane(w, ::core::ptr::null_mut::<window_pane>(), &raw mut lg);
    if lc.is_null() {
        window_pop_zoom(w);
        spawn_editor_free(es);
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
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
    sc.wp0 = (*w).active;
    sc.lc = lc;
    sc.argc = 1 as ::core::ffi::c_int;
    sc.argv = &raw mut cmd;
    sc.environ = env;
    sc.idx = -1 as ::core::ffi::c_int;
    sc.cwd = _PATH_TMP.as_ptr();
    sc.flags = SPAWN_FLOATING | SPAWN_MODAL | SPAWN_FLOATOVERZOOM;
    wp = spawn_pane(&raw mut sc, &raw mut cause);
    free(cmd as *mut ::core::ffi::c_void);
    environment::environ_free(env);
    if wp.is_null() {
        free(cause as *mut ::core::ffi::c_void);
        window_pop_zoom(w);
        spawn_editor_free(es);
        return ::core::ptr::null_mut::<spawn_editor_state>();
    }
    window_pop_zoom(w);
    options_set_number(
        (*wp).options,
        b"remain-on-exit\0".as_ptr() as *const ::core::ffi::c_char,
        0 as ::core::ffi::c_longlong,
    );
    (*es).pid = (*wp).pid;
    (*wp).editor = es as *mut spawn_editor_state;
    return es;
}
