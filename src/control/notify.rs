pub use crate::app::server_client::client;
use crate::platform::libc_bindings::free;

pub use crate::command::cmd_queue::cmdq_item;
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
    event_payload_get_client, event_payload_get_pane, event_payload_get_session,
    event_payload_get_string, event_payload_get_window, event_payload_print,
};

pub use crate::platform::libc_bindings::{u_int, uint64_t};
pub type events_cb = Option<
    unsafe extern "C" fn(
        *const ::core::ffi::c_char,
        *mut event_payload,
        *mut ::core::ffi::c_void,
    ) -> (),
>;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_35 {
    pub name: *const ::core::ffi::c_char,
    pub cb: events_cb,
}
pub use crate::platform::libc_bindings::NULL;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_CONTROL: ::core::ffi::c_int = 0x2000 as ::core::ffi::c_int;
pub const FORMAT_NONE: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
unsafe extern "C" fn control_pane_mode_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    wp = event_payload_get_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char);
    if !wp.is_null() {
        c = server_clients.tqh_first;
        while !c.is_null() {
            if !c.is_null()
                && (*c).flags & CLIENT_CONTROL as uint64_t != 0
                && !(*c).flags & CLIENT_EXIT as uint64_t != 0
                && !(*c).control_state.is_null()
            {
                control_notify_fmt(c, |line| {
                    write!(line, "%pane-mode-changed %{}", (*wp).id.get())
                });
            }
            c = (*c).entry.tqe_next;
        }
        return;
    }
    value = event_payload_print(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char);
    if value.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_fmt(c, |line| {
                line.bytes(b"%pane-mode-changed ");
                line.c_str(value);
            });
        }
        c = (*c).entry.tqe_next;
    }
    free(value as *mut ::core::ffi::c_void);
}
unsafe extern "C" fn control_window_layout_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut w: *mut window =
        event_payload_get_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char);
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut template: *const ::core::ffi::c_char = ::core::ptr::null::<::core::ffi::c_char>();
    let mut cp: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    if w.is_null() {
        return;
    }
    template = b"%layout-change #{window_id} #{window_layout} #{window_visible_layout} #{window_raw_flags}\0"
        .as_ptr() as *const ::core::ffi::c_char;
    if (*w).winlinks.tqh_first.is_null() || (*w).layout_root.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null())
            || (*c).session.is_null())
        {
            s = (*c).session;
            wl = winlink_find_by_window_id(&raw mut (*s).windows, (*w).id);
            if !wl.is_null() {
                ft = format_create(
                    (*c).core_handle
                        .expect("control notification client missing core handle"),
                    c,
                    ::core::ptr::null_mut::<cmdq_item>(),
                    FORMAT_NONE,
                    0 as ::core::ffi::c_int,
                );
                format_defaults(ft, c, s, wl, ::core::ptr::null_mut::<window_pane>());
                cp = format_expand(ft, template);
                format_free(ft);
                control_notify_fmt(c, |line| line.c_str(cp));
                free(cp as *mut ::core::ffi::c_void);
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_window_pane_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut w: *mut window =
        event_payload_get_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char);
    if w.is_null() || (*w).active.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_fmt(c, |line| {
                write!(
                    line,
                    "%window-pane-changed @{} %{}",
                    (*w).id.get(),
                    (*(*w).active).id.get()
                )
            });
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_window_unlinked_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut cs: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window =
        event_payload_get_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char);
    if w.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null())
            || (*c).session.is_null())
        {
            cs = (*c).session;
            if !winlink_find_by_window_id(&raw mut (*cs).windows, (*w).id).is_null() {
                control_notify_fmt(c, |line| write!(line, "%window-close @{}", (*w).id.get()));
            } else {
                control_notify_fmt(c, |line| {
                    write!(line, "%unlinked-window-close @{}", (*w).id.get())
                });
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_window_linked_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut cs: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window =
        event_payload_get_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char);
    if w.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null())
            || (*c).session.is_null())
        {
            cs = (*c).session;
            if !winlink_find_by_window_id(&raw mut (*cs).windows, (*w).id).is_null() {
                control_notify_fmt(c, |line| write!(line, "%window-add @{}", (*w).id.get()));
            } else {
                control_notify_fmt(c, |line| {
                    write!(line, "%unlinked-window-add @{}", (*w).id.get())
                });
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_window_renamed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut cs: *mut session = ::core::ptr::null_mut::<session>();
    let mut w: *mut window =
        event_payload_get_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char);
    if w.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null())
            || (*c).session.is_null())
        {
            cs = (*c).session;
            if !winlink_find_by_window_id(&raw mut (*cs).windows, (*w).id).is_null() {
                control_notify_fmt(c, |line| {
                    write!(line, "%window-renamed @{} ", (*w).id.get());
                    line.c_str((*w).name);
                });
            } else {
                control_notify_fmt(c, |line| {
                    write!(line, "%unlinked-window-renamed @{} ", (*w).id.get());
                    line.c_str((*w).name);
                });
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_client_session_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut cc: *mut client =
        event_payload_get_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    if cc.is_null() || (*cc).session.is_null() {
        return;
    }
    s = (*cc).session;
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !(!(!c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null())
            || (*c).session.is_null())
        {
            if cc == c {
                control_notify_fmt(c, |line| {
                    write!(line, "%session-changed ${} ", (*s).id.get());
                    line.c_str((*s).name);
                });
            } else {
                control_notify_fmt(c, |line| {
                    line.bytes(b"%client-session-changed ");
                    line.c_str((*cc).name);
                    write!(line, " ${} ", (*s).id.get());
                    line.c_str((*s).name);
                });
            }
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_client_detached_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut cc: *mut client =
        event_payload_get_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if cc.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_fmt(c, |line| {
                line.bytes(b"%client-detached ");
                line.c_str((*cc).name);
            });
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_session_renamed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut s: *mut session =
        event_payload_get_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if s.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_fmt(c, |line| {
                write!(line, "%session-renamed ${} ", (*s).id.get());
                line.c_str((*s).name);
            });
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_session_created_cb(
    _name: *const ::core::ffi::c_char,
    _ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_fmt(c, |line| line.bytes(b"%sessions-changed"));
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_session_closed_cb(
    _name: *const ::core::ffi::c_char,
    _ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_fmt(c, |line| line.bytes(b"%sessions-changed"));
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_session_window_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut s: *mut session =
        event_payload_get_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if s.is_null() || (*s).curw.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_fmt(c, |line| {
                write!(
                    line,
                    "%session-window-changed ${} @{}",
                    (*s).id.get(),
                    (*(*(*s).curw).window).id.get()
                )
            });
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_paste_buffer_changed_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut pbname: *const ::core::ffi::c_char =
        event_payload_get_string(ep, b"paste_buffer\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if pbname.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_fmt(c, |line| {
                line.bytes(b"%paste-buffer-changed ");
                line.c_str(pbname);
            });
        }
        c = (*c).entry.tqe_next;
    }
}
unsafe extern "C" fn control_paste_buffer_deleted_cb(
    _name: *const ::core::ffi::c_char,
    mut ep: *mut event_payload,
    _sink_data: *mut ::core::ffi::c_void,
) {
    let mut pbname: *const ::core::ffi::c_char =
        event_payload_get_string(ep, b"paste_buffer\0".as_ptr() as *const ::core::ffi::c_char);
    let mut c: *mut client = ::core::ptr::null_mut::<client>();
    if pbname.is_null() {
        return;
    }
    c = server_clients.tqh_first;
    while !c.is_null() {
        if !c.is_null()
            && (*c).flags & CLIENT_CONTROL as uint64_t != 0
            && !(*c).flags & CLIENT_EXIT as uint64_t != 0
            && !(*c).control_state.is_null()
        {
            control_notify_fmt(c, |line| {
                line.bytes(b"%paste-buffer-deleted ");
                line.c_str(pbname);
            });
        }
        c = (*c).entry.tqe_next;
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_build_events() {
    static mut events: [C2Rust_Unnamed_35; 14] = [
        C2Rust_Unnamed_35 {
            name: b"pane-mode-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_pane_mode_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"window-layout-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_window_layout_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"window-pane-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_window_pane_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"window-unlinked\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_window_unlinked_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"window-linked\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_window_linked_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"window-renamed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_window_renamed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"client-session-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_client_session_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"client-detached\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_client_detached_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"session-renamed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_session_renamed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"session-created\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_session_created_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"session-closed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_session_closed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"session-window-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_session_window_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"paste-buffer-changed\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_paste_buffer_changed_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
        C2Rust_Unnamed_35 {
            name: b"paste-buffer-deleted\0".as_ptr() as *const ::core::ffi::c_char,
            cb: Some(
                control_paste_buffer_deleted_cb
                    as unsafe extern "C" fn(
                        *const ::core::ffi::c_char,
                        *mut event_payload,
                        *mut ::core::ffi::c_void,
                    ) -> (),
            ),
        },
    ];
    let mut i: u_int = 0;
    i = 0 as u_int;
    while (i as usize)
        < ::core::mem::size_of::<[C2Rust_Unnamed_35; 14]>()
            .wrapping_div(::core::mem::size_of::<C2Rust_Unnamed_35>())
    {
        events_add_sink(events[i as usize].name, events[i as usize].cb, NULL);
        i = i.wrapping_add(1);
    }
}
