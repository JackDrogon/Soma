pub use crate::app::server_client::client;
use crate::platform::libc_bindings::free;
use std::ptr;

pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_expand, format_free};
pub use crate::mux::session::session;

use crate::mux::window::winlink_find_by_window_id;
pub use crate::mux::window::{window, window_pane, winlink};

use crate::app::server::clients as server_clients;
use crate::control::control_notify_fmt;
use crate::events::events_add_sink;
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_get_client, event_payload_get_pane, event_payload_get_session, event_payload_get_string,
    event_payload_get_window, event_payload_print,
};

#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub name: *const ::core::ffi::c_char,
    pub cb: unsafe fn(*const ::core::ffi::c_char, *mut event_payload),
}
pub const CLIENT_EXIT: u64 = 0x4;
pub const CLIENT_CONTROL: u64 = 0x2000;
pub const FORMAT_NONE: i32 = 0;
unsafe fn control_pane_mode_changed_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut c: *mut client = ptr::null_mut();
    wp = event_payload_get_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char);
    if !wp.is_null() {
        c = server_clients.tqh_first;
        while !c.is_null() {
            if !c.is_null()
                && (*c).flags & CLIENT_CONTROL != 0
                && !(*c).flags & CLIENT_EXIT != 0
                && !(*c)
                    .control_state
                    .is_null()
            {
                control_notify_fmt(c, |line| {
                    write!(
                        line,
                        "%pane-mode-changed %{}",
                        (*wp)
                            .id
                            .get()
                    )
                });
            }
            c = (*c)
                .entry
                .tqe_next;
        }
        return;
    }
    // Without a pane item there is nothing to report; an item that prints as
    // nothing is still reported, as an empty pane.
    let Some(value) = event_payload_print(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char) else {
        return;
    };
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null()
        {
            control_notify_fmt(c, |line| {
                line.bytes(b"%pane-mode-changed ");
                line.bytes(value.as_bytes());
            });
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_window_layout_changed_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut c: *mut client = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut w: *mut window = event_payload_get_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char);
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut template: *const ::core::ffi::c_char = ptr::null();
    let mut cp: *mut ::core::ffi::c_char = ptr::null_mut();
    if w.is_null() {
        return;
    }
    template = b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}\0"
        .as_ptr() as *const ::core::ffi::c_char;
    if (*w)
        .winlinks
        .is_empty()
        || (*w)
            .layout_root()
            .is_none()
    {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null())
            || (*c)
                .session
                .is_null())
        {
            s = (*c).session;
            wl = winlink_find_by_window_id(&raw mut (*s).windows, (*w).id);
            if !wl.is_null() {
                ft = format_create(
                    (*c).core_handle
                        .expect("control notification client missing core handle"),
                    c,
                    ptr::null_mut(),
                    FORMAT_NONE,
                    0,
                );
                format_defaults(ft, c, s, wl, ptr::null_mut());
                cp = format_expand(ft, template);
                format_free(ft);
                control_notify_fmt(c, |line| line.c_str(cp));
                free(cp as *mut ::core::ffi::c_void);
            }
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_window_pane_changed_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut c: *mut client = ptr::null_mut();
    let w = event_payload_get_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char);
    // SAFETY: the payload retains the window, and the registry keeps its active pane alive; notifying
    // control clients mutates neither.
    let Some(window) = w.as_ref() else {
        return;
    };
    let Some(active_pane) = window
        .active()
        .as_ref()
    else {
        return;
    };
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null()
        {
            control_notify_fmt(c, |line| {
                write!(
                    line,
                    "%window-pane-changed @{} %{}",
                    window
                        .id
                        .get(),
                    active_pane
                        .id
                        .get()
                )
            });
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_window_unlinked_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut c: *mut client = ptr::null_mut();
    let mut cs: *mut session = ptr::null_mut();
    let mut w: *mut window = event_payload_get_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char);
    if w.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null())
            || (*c)
                .session
                .is_null())
        {
            cs = (*c).session;
            if !winlink_find_by_window_id(&raw mut (*cs).windows, (*w).id).is_null() {
                control_notify_fmt(c, |line| {
                    write!(
                        line,
                        "%window-close @{}",
                        (*w).id
                            .get()
                    )
                });
            } else {
                control_notify_fmt(c, |line| {
                    write!(
                        line,
                        "%unlinked-window-close @{}",
                        (*w).id
                            .get()
                    )
                });
            }
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_window_linked_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut c: *mut client = ptr::null_mut();
    let mut cs: *mut session = ptr::null_mut();
    let mut w: *mut window = event_payload_get_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char);
    if w.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null())
            || (*c)
                .session
                .is_null())
        {
            cs = (*c).session;
            if !winlink_find_by_window_id(&raw mut (*cs).windows, (*w).id).is_null() {
                control_notify_fmt(c, |line| {
                    write!(
                        line,
                        "%window-add @{}",
                        (*w).id
                            .get()
                    )
                });
            } else {
                control_notify_fmt(c, |line| {
                    write!(
                        line,
                        "%unlinked-window-add @{}",
                        (*w).id
                            .get()
                    )
                });
            }
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_window_renamed_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut c: *mut client = ptr::null_mut();
    let mut cs: *mut session = ptr::null_mut();
    let mut w: *mut window = event_payload_get_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char);
    if w.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null())
            || (*c)
                .session
                .is_null())
        {
            cs = (*c).session;
            if !winlink_find_by_window_id(&raw mut (*cs).windows, (*w).id).is_null() {
                control_notify_fmt(c, |line| {
                    write!(
                        line,
                        "%window-renamed @{} ",
                        (*w).id
                            .get()
                    );
                    line.c_str((*w).name);
                });
            } else {
                control_notify_fmt(c, |line| {
                    write!(
                        line,
                        "%unlinked-window-renamed @{} ",
                        (*w).id
                            .get()
                    );
                    line.c_str((*w).name);
                });
            }
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_client_session_changed_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut cc: *mut client = event_payload_get_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    if cc.is_null()
        || (*cc)
            .session
            .is_null()
    {
        return;
    }
    s = (*cc).session;
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null())
            || (*c)
                .session
                .is_null())
        {
            if cc == c {
                control_notify_fmt(c, |line| {
                    write!(
                        line,
                        "%session-changed ${} ",
                        (*s).id
                            .get()
                    );
                    line.c_str(
                        (*s).name
                            .as_ptr(),
                    );
                });
            } else {
                control_notify_fmt(c, |line| {
                    line.bytes(b"%client-session-changed ");
                    line.c_str((*cc).name);
                    write!(
                        line,
                        " ${} ",
                        (*s).id
                            .get()
                    );
                    line.c_str(
                        (*s).name
                            .as_ptr(),
                    );
                });
            }
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_client_detached_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut cc: *mut client = event_payload_get_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ptr::null_mut();
    if cc.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null()
        {
            control_notify_fmt(c, |line| {
                line.bytes(b"%client-detached ");
                line.c_str((*cc).name);
            });
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_session_renamed_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut s: *mut session = event_payload_get_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ptr::null_mut();
    if s.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null()
        {
            control_notify_fmt(c, |line| {
                write!(
                    line,
                    "%session-renamed ${} ",
                    (*s).id
                        .get()
                );
                line.c_str(
                    (*s).name
                        .as_ptr(),
                );
            });
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_session_created_cb(_name: *const ::core::ffi::c_char, _ep: *mut event_payload) {
    let mut c: *mut client = ptr::null_mut();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null()
        {
            control_notify_fmt(c, |line| line.bytes(b"%sessions-changed"));
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_session_closed_cb(_name: *const ::core::ffi::c_char, _ep: *mut event_payload) {
    let mut c: *mut client = ptr::null_mut();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null()
        {
            control_notify_fmt(c, |line| line.bytes(b"%sessions-changed"));
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_session_window_changed_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let s = event_payload_get_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ptr::null_mut();
    // SAFETY: the payload retains the session, and the registry keeps its current link and window alive;
    // notifying control clients mutates neither.
    let Some(session) = s.as_ref() else {
        return;
    };
    let Some(current) = session
        .current()
        .as_ref()
    else {
        return;
    };
    let window = &*current.window();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null()
        {
            control_notify_fmt(c, |line| {
                write!(
                    line,
                    "%session-window-changed ${} @{}",
                    session
                        .id
                        .get(),
                    window
                        .id
                        .get()
                )
            });
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_paste_buffer_changed_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut pbname: *const ::core::ffi::c_char =
        event_payload_get_string(ep, b"paste_buffer\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ptr::null_mut();
    if pbname.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null()
        {
            control_notify_fmt(c, |line| {
                line.bytes(b"%paste-buffer-changed ");
                line.c_str(pbname);
            });
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_paste_buffer_deleted_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut pbname: *const ::core::ffi::c_char =
        event_payload_get_string(ep, b"paste_buffer\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ptr::null_mut();
    if pbname.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL != 0
            && !(*c).flags & CLIENT_EXIT != 0
            && !(*c)
                .control_state
                .is_null()
        {
            control_notify_fmt(c, |line| {
                line.bytes(b"%paste-buffer-deleted ");
                line.c_str(pbname);
            });
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
pub unsafe extern "C" fn control_build_events() {
    static mut events: [C2Rust_Unnamed_35; 14] = [
        C2Rust_Unnamed_35 {
            name: b"pane-mode-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_pane_mode_changed_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_window_layout_changed_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"window-pane-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_window_pane_changed_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_window_unlinked_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"window-linked\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_window_linked_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"window-renamed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_window_renamed_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"client-session-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_client_session_changed_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"client-detached\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_client_detached_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"session-renamed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_session_renamed_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"session-created\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_session_created_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"session-closed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_session_closed_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"session-window-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_session_window_changed_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"paste-buffer-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_paste_buffer_changed_cb,
        },
        C2Rust_Unnamed_35 {
            name: b"paste-buffer-deleted\0".as_ptr() as *const ::core::ffi::c_char,
            cb: control_paste_buffer_deleted_cb,
        },
    ];
    for event in events {
        events_add_sink(event.name, move |name, ep| (event.cb)(name, ep));
    }
}
