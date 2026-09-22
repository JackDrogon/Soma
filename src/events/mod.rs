pub mod hooks;
pub mod monitor;
pub mod payload;

use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::platform::libc_bindings::{free, strcmp};

use crate::command::cmd_find::{
    cmd_find_from_client, cmd_find_from_pane, cmd_find_from_session, cmd_find_from_window,
    cmd_find_from_winlink,
};
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_free, event_payload_log, event_payload_set_client,
    event_payload_set_int, event_payload_set_pane, event_payload_set_session,
    event_payload_set_string, event_payload_set_target, event_payload_set_window,
};
use crate::mux::session::session_alive;

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn log_get_level() -> ::core::ffi::c_int;
}
pub use crate::platform::libc_bindings::{size_t, u_int};

#[derive(Copy, Clone)]
#[repr(C)]
pub struct events_sink {
    pub name: *mut ::core::ffi::c_char,
    pub cb: events_cb,
    pub data: *mut ::core::ffi::c_void,
    pub dead: ::core::ffi::c_int,
    pub generation: u_int,
    pub entry: C2Rust_Unnamed_35,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub tqe_next: *mut events_sink,
    pub tqe_prev: *mut *mut events_sink,
}
pub type events_cb = Option<
    unsafe extern "C" fn(
        *const ::core::ffi::c_char,
        *mut event_payload,
        *mut ::core::ffi::c_void,
    ) -> (),
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct events_sinks {
    pub tqh_first: *mut events_sink,
    pub tqh_last: *mut *mut events_sink,
}
static mut events_sinks: events_sinks = events_sinks {
    tqh_first: ::core::ptr::null_mut::<events_sink>(),
    tqh_last: ::core::ptr::null_mut::<*mut events_sink>(),
};
static mut events_dispatching: u_int = 0;
static mut events_generation: u_int = 0;
unsafe extern "C" fn events_free_sink(mut es: *mut events_sink) {
    if !(*es).entry.tqe_next.is_null() {
        (*(*es).entry.tqe_next).entry.tqe_prev = (*es).entry.tqe_prev;
    } else {
        events_sinks.tqh_last = (*es).entry.tqe_prev;
    }
    *(*es).entry.tqe_prev = (*es).entry.tqe_next;
    free((*es).name as *mut ::core::ffi::c_void);
    free(es as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn events_free_dead() {
    let mut es: *mut events_sink = ::core::ptr::null_mut::<events_sink>();
    let mut es1: *mut events_sink = ::core::ptr::null_mut::<events_sink>();
    es = events_sinks.tqh_first;
    while !es.is_null() && {
        es1 = (*es).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if (*es).dead != 0 {
            events_free_sink(es);
        }
        es = es1;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn events_add_sink(
    mut name: *const ::core::ffi::c_char,
    mut cb: events_cb,
    mut data: *mut ::core::ffi::c_void,
) -> *mut events_sink {
    let mut es: *mut events_sink = ::core::ptr::null_mut::<events_sink>();
    es = xcalloc(1 as size_t, ::core::mem::size_of::<events_sink>()) as *mut events_sink;
    (*es).name = xstrdup(name);
    (*es).cb = cb;
    (*es).data = data;
    events_generation = events_generation.wrapping_add(1);
    (*es).generation = events_generation;
    (*es).entry.tqe_next = ::core::ptr::null_mut::<events_sink>();
    (*es).entry.tqe_prev = events_sinks.tqh_last;
    *events_sinks.tqh_last = es;
    events_sinks.tqh_last = &raw mut (*es).entry.tqe_next;
    return es;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn events_remove_sink(mut es: *mut events_sink) {
    if !es.is_null() && (*es).dead == 0 {
        if events_dispatching != 0 as u_int {
            (*es).dead = 1 as ::core::ffi::c_int;
        } else {
            events_free_sink(es);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn events_fire(
    mut name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
) {
    let mut es: *mut events_sink = ::core::ptr::null_mut::<events_sink>();
    let mut generation: u_int = events_generation;
    event_payload_set_string(
        ep,
        b"event\0".as_ptr() as *const ::core::ffi::c_char,
        b"%s\0".as_ptr() as *const ::core::ffi::c_char,
        name,
    );
    if log_get_level() != 0 as ::core::ffi::c_int {
        event_payload_log(
            ep,
            b"%s: %s: \0".as_ptr() as *const ::core::ffi::c_char,
            b"events_fire\0".as_ptr() as *const ::core::ffi::c_char,
            name,
        );
    }
    events_dispatching = events_dispatching.wrapping_add(1);
    es = events_sinks.tqh_first;
    while !es.is_null() {
        if !((*es).dead != 0 || (*es).generation > generation) {
            if strcmp((*es).name, name) == 0 as ::core::ffi::c_int {
                (*es).cb.expect("non-null function pointer")(name, ep, (*es).data);
            }
        }
        es = (*es).entry.tqe_next;
    }
    events_dispatching = events_dispatching.wrapping_sub(1);
    if events_dispatching == 0 as u_int {
        events_free_dead();
    }
    event_payload_free(ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn events_fire_client(
    mut name: *const ::core::ffi::c_char,
    mut c: *mut client,
) {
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
    ep = event_payload_create();
    cmd_find_from_client(&raw mut fs, c, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char, c);
    if !fs.s.is_null() {
        event_payload_set_session(
            ep,
            b"session\0".as_ptr() as *const ::core::ffi::c_char,
            fs.s,
        );
    }
    if !fs.w.is_null() {
        event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, fs.w);
    }
    if !fs.wl.is_null() {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            (*fs.wl).idx,
        );
    } else if fs.idx != -1 as ::core::ffi::c_int {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            fs.idx,
        );
    }
    if !fs.wp.is_null() {
        event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, fs.wp);
    }
    events_fire(name, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn events_fire_session(
    mut name: *const ::core::ffi::c_char,
    mut s: *mut session,
) {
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
    ep = event_payload_create();
    if session_alive(s) != 0 {
        cmd_find_from_session(&raw mut fs, s, 0 as ::core::ffi::c_int);
        event_payload_set_target(ep, &raw mut fs);
    }
    event_payload_set_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char, s);
    events_fire(name, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn events_fire_window(
    mut name: *const ::core::ffi::c_char,
    mut w: *mut window,
) {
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
    ep = event_payload_create();
    cmd_find_from_window(&raw mut fs, w, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, w);
    events_fire(name, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn events_fire_pane(
    mut name: *const ::core::ffi::c_char,
    mut wp: *mut window_pane,
) {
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
    ep = event_payload_create();
    cmd_find_from_pane(&raw mut fs, wp, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).window,
    );
    events_fire(name, ep);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn events_fire_winlink(
    mut name: *const ::core::ffi::c_char,
    mut wl: *mut winlink,
) {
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
    ep = event_payload_create();
    cmd_find_from_winlink(&raw mut fs, wl, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_session(
        ep,
        b"session\0".as_ptr() as *const ::core::ffi::c_char,
        (*wl).session,
    );
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wl).window,
    );
    event_payload_set_int(
        ep,
        b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
        (*wl).idx,
    );
    events_fire(name, ep);
}
unsafe extern "C" fn c2rust_run_static_initializers() {
    events_sinks = events_sinks {
        tqh_first: ::core::ptr::null_mut::<events_sink>(),
        tqh_last: &raw mut events_sinks.tqh_first,
    };
}
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "windows", unsafe(link_section = ".CRT$XIB"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static INIT_ARRAY: [unsafe extern "C" fn(); 1] = [c2rust_run_static_initializers];
