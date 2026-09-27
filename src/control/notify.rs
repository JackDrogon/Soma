pub use crate::app::server_client::client;
use std::ptr;

pub use crate::format::format_tree;
use crate::format::{format_create, format_defaults, format_free};
pub use crate::mux::session::session;

pub use crate::mux::window::winlink;
use crate::mux::window::winlink_find_by_window_id;

use crate::app::server::clients as server_clients;
use crate::control::control_notify_fmt;
use crate::events::events_add_sink;
pub use crate::events::payload::event_payload;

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
    let pane = (&*ep).pane(b"pane");
    let mut c: *mut client = ptr::null_mut();
    if let Some(pane) = pane {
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
                        (*pane)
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
    let Some(value) = (&*ep).printed(b"pane") else {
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
                line.bytes(&value);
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
    let Some(w) = (&*ep).window(b"window") else {
        return;
    };
    let mut ft: *mut format_tree = ptr::null_mut();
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
                let expanded = (&mut *ft).expand(
                    b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}",
                );
                format_free(ft);
                control_notify_fmt(c, |line| line.bytes(&expanded));
            }
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_window_pane_changed_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let mut c: *mut client = ptr::null_mut();
    let Some(w) = (&*ep).window(b"window") else {
        return;
    };
    // SAFETY: the payload retains the window, and the registry keeps its active pane alive; notifying
    // control clients mutates neither.
    let window = &*w;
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
    let Some(w) = (&*ep).window(b"window") else {
        return;
    };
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
    let Some(w) = (&*ep).window(b"window") else {
        return;
    };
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
    let Some(w) = (&*ep).window(b"window") else {
        return;
    };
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
    let Some(cc) = (&*ep).client(b"client") else {
        return;
    };
    let mut c: *mut client = ptr::null_mut();
    let mut s: *mut session = ptr::null_mut();
    if (*cc)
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
                    line.bytes(
                        (*s).name
                            .as_bytes(),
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
                    line.bytes(
                        (*s).name
                            .as_bytes(),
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
    let Some(cc) = (&*ep).client(b"client") else {
        return;
    };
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
    let Some(s) = (&*ep).session(b"session") else {
        return;
    };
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
            control_notify_fmt(c, |line| {
                write!(
                    line,
                    "%session-renamed ${} ",
                    (*s).id
                        .get()
                );
                line.bytes(
                    (*s).name
                        .as_bytes(),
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
    let Some(s) = (&*ep).session(b"session") else {
        return;
    };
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
    let Some(buffer_name) = (&*ep).get(b"paste_buffer") else {
        return;
    };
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
            control_notify_fmt(c, |line| {
                line.bytes(b"%paste-buffer-changed ");
                line.bytes(buffer_name);
            });
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
unsafe fn control_paste_buffer_deleted_cb(_name: *const ::core::ffi::c_char, mut ep: *mut event_payload) {
    let Some(buffer_name) = (&*ep).get(b"paste_buffer") else {
        return;
    };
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
            control_notify_fmt(c, |line| {
                line.bytes(b"%paste-buffer-deleted ");
                line.bytes(buffer_name);
            });
        }
        c = (*c)
            .entry
            .tqe_next;
    }
}
pub unsafe fn control_build_events() {
    const EVENTS: [C2Rust_Unnamed_35; 14] = [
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
    for event in EVENTS {
        events_add_sink(event.name, move |name, ep| (event.cb)(name, ep));
    }
}
