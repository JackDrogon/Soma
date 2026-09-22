pub mod notify;

use crate::app::log::fatal;
use crate::app::server::clients as server_clients;
pub use crate::app::server_client::{client, key_event};
use crate::app::server_client::{client_identified, server_client_control_closed};
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_parse::cmd_parse_and_append;
pub use crate::command::cmd_parse::{cmd_parse_input, cmd_parse_status};
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::command::cmd_queue::{cmdq_append, cmdq_free_state, cmdq_get_client, cmdq_new_state};
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::platform::libc_bindings::{__errno_location, ENOMEM, free, memcpy, poll};
use crate::platform::opaque::OpaqueBox;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::CStr;
use std::ops::Bound;

pub use crate::command::cmd::cmd_retval;
pub use crate::command::cmd_queue::cmdq_item;
use crate::mux::PaneId;
pub use crate::mux::session::session;
use crate::mux::window::window_pane_find_by_id;
pub use crate::mux::window::{window, window_pane, window_pane_offset, winlink, winlinks};

pub use crate::command::cmd_queue::cmdq_state;
use crate::events::monitor::{monitor_add, monitor_create_client, monitor_destroy, monitor_remove};
pub use crate::events::monitor::{monitor_change, monitor_set, monitor_type};

use std::fs::File;
use std::io::{Read, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use crate::app::driver::{CoreStep, IoContext};
use crate::app::endpoint::{
    EndpointCloseError, EndpointHandle, NativeEndpoint, begin_close_set, poll_close_set,
};
use crate::process::job_driver::{JobDriverEvent, JobTerminalCause};
use crate::runtime::buffer::Buffer;
use crate::runtime::fd::{FdClass, classify};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;
use crate::runtime::witness::Descriptor;

unsafe extern "C" {
    unsafe fn xcalloc(_: size_t, _: size_t) -> *mut ::core::ffi::c_void;
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    unsafe fn get_timer() -> uint64_t;
    unsafe fn cmdq_guard(_: *mut cmdq_item, _: *const ::core::ffi::c_char, _: ::core::ffi::c_int);
    unsafe fn winlink_find_by_window(_: *mut winlinks, _: *mut window) -> *mut winlink;
    unsafe fn window_pane_get_new_data(
        _: *mut window_pane,
        _: *mut window_pane_offset,
        _: *mut size_t,
    ) -> *mut ::core::ffi::c_void;
    unsafe fn window_pane_update_used_data(
        _: *mut window_pane,
        _: *mut window_pane_offset,
        _: size_t,
    );
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
pub use crate::platform::libc_bindings::{nfds_t, pollfd, size_t, u_char, u_int, uint64_t};
pub use crate::runtime::evbuffer_eol_style;
#[repr(C)]
pub struct control_state {
    pub panes: control_panes,
    pub windows: control_windows,
    pub pending_list: C2Rust_Unnamed_40,
    pub pending_count: u_int,
    pub all_blocks: C2Rust_Unnamed_37,
    pub queued_reply_bytes: size_t,
    // Native endpoints (WP7). With CLIENT_CONTROLCONTROL both handles are the
    // same endpoint. Encoding of pending pane output is demand driven: it runs
    // when output is queued while nothing is in flight, and on write progress.
    pub read_endpoint: EndpointHandle,
    pub write_endpoint: EndpointHandle,
    write_immediate: *mut ::core::ffi::c_void,
    pub encode_requested: ::core::ffi::c_int,
    read_ready: ::core::ffi::c_int,
    read_eof_pending: ::core::ffi::c_int,
    pub lifecycle: ::core::ffi::c_int,
    pub close_failure_reported: ::core::ffi::c_int,
    pub subs: *mut monitor_set,
    pub guard_depth: ::core::ffi::c_int,
    deferred: OpaqueBox<DeferredLines>,
}

/// Notification lines held back while a `%begin`/`%end` guard block is open,
/// in the order they were produced.
///
/// The state that holds this queue owns it outright: it is built by
/// [`control_state_new`] and released when that `Box` drops. `VecDeque` has no
/// C layout and the state is still reached by pointer from generated `extern`
/// declarations, so the field is declared through [`OpaqueBox`]; that changes
/// the declared layout only, never the ownership.
type DeferredLines = VecDeque<Vec<u8>>;

/// A control output that is not pollable, written synchronously. The file
/// carries its own census witness because no endpoint or resource root holds
/// this descriptor on the client's behalf.
struct ImmediateControlOutput {
    file: Descriptor<File>,
    failed: bool,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_37 {
    pub tqh_first: *mut control_block,
    pub tqh_last: *mut *mut control_block,
}
#[repr(C)]
pub struct control_block {
    pub size: size_t,
    /// The reply line this block carries, owned like the deferred queue is:
    /// declared behind an [`OpaqueBox`] because the block is still reached by
    /// pointer from generated `extern` declarations. `None` on a `%output`
    /// block, which carries pane data counted by `size` instead.
    line: Option<OpaqueBox<Vec<u8>>>,
    pub t: uint64_t,
    pub entry: C2Rust_Unnamed_39,
    pub all_entry: C2Rust_Unnamed_38,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_38 {
    pub tqe_next: *mut control_block,
    pub tqe_prev: *mut *mut control_block,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_39 {
    pub tqe_next: *mut control_block,
    pub tqe_prev: *mut *mut control_block,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_40 {
    pub tqh_first: *mut control_pane,
    pub tqh_last: *mut *mut control_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct control_pane {
    pub pane: u_int,
    pub offset: window_pane_offset,
    pub queued: window_pane_offset,
    pub flags: ::core::ffi::c_int,
    pub pending_flag: ::core::ffi::c_int,
    pub pending_entry: C2Rust_Unnamed_43,
    pub blocks: C2Rust_Unnamed_42,
    pub entry: C2Rust_Unnamed_41,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_41 {
    pub rbe_left: *mut control_pane,
    pub rbe_right: *mut control_pane,
    pub rbe_parent: *mut control_pane,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_42 {
    pub tqh_first: *mut control_block,
    pub tqh_last: *mut *mut control_block,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_43 {
    pub tqe_next: *mut control_pane,
    pub tqe_prev: *mut *mut control_pane,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct control_windows {
    pub rbh_root: *mut control_window,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct control_window {
    pub window: u_int,
    pub sx: u_int,
    pub sy: u_int,
    pub entry: C2Rust_Unnamed_44,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct C2Rust_Unnamed_44 {
    pub rbe_left: *mut control_window,
    pub rbe_right: *mut control_window,
    pub rbe_parent: *mut control_window,
    pub rbe_color: ::core::ffi::c_int,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct control_panes {
    pub rbh_root: *mut control_pane,
}
pub use crate::platform::libc_bindings::{EAGAIN, EINTR, INFTIM, POLLIN, SIZE_MAX};
pub const EV_READ: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const EV_WRITE: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub use crate::platform::libc_bindings::NULL;
pub const RB_BLACK: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
pub const RB_RED: ::core::ffi::c_int = 1 as ::core::ffi::c_int;
pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const CMDQ_STATE_CONTROL: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_CONTROLCONTROL: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL_NOOUTPUT: ::core::ffi::c_int = 0x4000000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL_PAUSEAFTER: ::core::ffi::c_ulonglong =
    0x100000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_CONTROL_DISCARD: ::core::ffi::c_ulonglong =
    0x1000000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_UNATTACHEDFLAGS: ::core::ffi::c_int = CLIENT_DEAD | CLIENT_SUSPENDED | CLIENT_EXIT;
pub const MONITOR_NOTIFY_INITIAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CONTROL_PANE_OFF: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const CONTROL_PANE_PAUSED: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const CONTROL_BUFFER_LOW: ::core::ffi::c_int = 512 as ::core::ffi::c_int;
pub const CONTROL_BUFFER_HIGH: ::core::ffi::c_int = 8192 as ::core::ffi::c_int;
pub const CONTROL_WRITE_MINIMUM: ::core::ffi::c_int = 32 as ::core::ffi::c_int;
pub const CONTROL_MAXIMUM_AGE: ::core::ffi::c_int = 300000 as ::core::ffi::c_int;
pub const CONTROL_MAXIMUM_REPLY_BUFFER: ::core::ffi::c_int =
    64 as ::core::ffi::c_int * 1024 as ::core::ffi::c_int * 1024 as ::core::ffi::c_int;
pub const CONTROL_IGNORE_FLAGS: ::core::ffi::c_int =
    CLIENT_CONTROL_NOOUTPUT | CLIENT_UNATTACHEDFLAGS;

static mut CONTROL_PANE_TREES: BTreeMap<usize, BTreeMap<u_int, *mut control_pane>> =
    BTreeMap::new();
static mut CONTROL_PANE_OWNER: BTreeMap<usize, usize> = BTreeMap::new();
static mut CONTROL_WINDOW_TREES: BTreeMap<usize, BTreeMap<u_int, *mut control_window>> =
    BTreeMap::new();
static mut CONTROL_WINDOW_OWNER: BTreeMap<usize, usize> = BTreeMap::new();

unsafe extern "C" fn control_panes_RB_MINMAX(
    mut head: *mut control_panes,
    mut val: ::core::ffi::c_int,
) -> *mut control_pane {
    let Some(tree) = (*(&raw mut CONTROL_PANE_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_panes_RB_REMOVE(
    mut head: *mut control_panes,
    mut elm: *mut control_pane,
) -> *mut control_pane {
    (*(&raw mut CONTROL_PANE_OWNER)).remove(&(elm as usize));
    let trees = &raw mut CONTROL_PANE_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&(*elm).pane);
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn control_panes_RB_FIND(
    mut head: *mut control_panes,
    mut elm: *mut control_pane,
) -> *mut control_pane {
    return (*(&raw mut CONTROL_PANE_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&(*elm).pane))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_panes_RB_INSERT(
    mut head: *mut control_panes,
    mut elm: *mut control_pane,
) -> *mut control_pane {
    let tree = (*(&raw mut CONTROL_PANE_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry((*elm).pane) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut CONTROL_PANE_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<control_pane>();
}
unsafe extern "C" fn control_panes_RB_NEXT(mut elm: *mut control_pane) -> *mut control_pane {
    let Some(head) = (*(&raw mut CONTROL_PANE_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut CONTROL_PANE_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded((*elm).pane), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_windows_RB_FIND(
    mut head: *mut control_windows,
    mut elm: *mut control_window,
) -> *mut control_window {
    return (*(&raw mut CONTROL_WINDOW_TREES))
        .get(&(head as usize))
        .and_then(|tree| tree.get(&(*elm).window))
        .copied()
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_windows_RB_MINMAX(
    mut head: *mut control_windows,
    mut val: ::core::ffi::c_int,
) -> *mut control_window {
    let Some(tree) = (*(&raw mut CONTROL_WINDOW_TREES)).get(&(head as usize)) else {
        return ::core::ptr::null_mut();
    };
    let ptr = if val < 0 as ::core::ffi::c_int {
        tree.values().next()
    } else {
        tree.values().next_back()
    };
    return ptr.copied().unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_windows_RB_REMOVE(
    mut head: *mut control_windows,
    mut elm: *mut control_window,
) -> *mut control_window {
    (*(&raw mut CONTROL_WINDOW_OWNER)).remove(&(elm as usize));
    let trees = &raw mut CONTROL_WINDOW_TREES;
    let empty = if let Some(tree) = (*trees).get_mut(&(head as usize)) {
        tree.remove(&(*elm).window);
        tree.is_empty()
    } else {
        false
    };
    if empty {
        (*trees).remove(&(head as usize));
    }
    return elm;
}
unsafe extern "C" fn control_windows_RB_NEXT(mut elm: *mut control_window) -> *mut control_window {
    let Some(head) = (*(&raw mut CONTROL_WINDOW_OWNER))
        .get(&(elm as usize))
        .copied()
    else {
        return ::core::ptr::null_mut();
    };
    let Some(tree) = (*(&raw mut CONTROL_WINDOW_TREES)).get(&head) else {
        return ::core::ptr::null_mut();
    };
    return tree
        .range((Bound::Excluded((*elm).window), Bound::Unbounded))
        .next()
        .map(|(_, ptr)| *ptr)
        .unwrap_or(::core::ptr::null_mut());
}
unsafe extern "C" fn control_windows_RB_INSERT(
    mut head: *mut control_windows,
    mut elm: *mut control_window,
) -> *mut control_window {
    let tree = (*(&raw mut CONTROL_WINDOW_TREES))
        .entry(head as usize)
        .or_default();
    match tree.entry((*elm).window) {
        std::collections::btree_map::Entry::Occupied(occupied) => return *occupied.get(),
        std::collections::btree_map::Entry::Vacant(vacant) => {
            vacant.insert(elm);
        }
    }
    (*(&raw mut CONTROL_WINDOW_OWNER)).insert(elm as usize, head as usize);
    let _ = head;
    return ::core::ptr::null_mut::<control_window>();
}
unsafe extern "C" fn control_free_block(mut cs: *mut control_state, mut cb: *mut control_block) {
    let line = control_take_block_line(cb);
    // A block still holding an unwritten reply gives its charge back; a
    // partially written one already had `size` decremented to zero elsewhere,
    // so only a whole line is ever refunded.
    if let Some(line) = line.filter(|_| (*cb).size == 0 as size_t) {
        let size = control_reply_charge(&line);
        if (*cs).queued_reply_bytes > size {
            (*cs).queued_reply_bytes = (*cs).queued_reply_bytes.wrapping_sub(size);
        } else {
            (*cs).queued_reply_bytes = 0 as size_t;
        }
    }
    if !(*cb).all_entry.tqe_next.is_null() {
        (*(*cb).all_entry.tqe_next).all_entry.tqe_prev = (*cb).all_entry.tqe_prev;
    } else {
        (*cs).all_blocks.tqh_last = (*cb).all_entry.tqe_prev;
    }
    *(*cb).all_entry.tqe_prev = (*cb).all_entry.tqe_next;
    drop(Box::from_raw(cb));
}
unsafe extern "C" fn control_get_pane(
    mut c: *mut client,
    mut wp: *mut window_pane,
) -> *mut control_pane {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: control_pane = control_pane {
        pane: (*wp).id.get(),
        offset: window_pane_offset { used: 0 },
        queued: window_pane_offset { used: 0 },
        flags: 0,
        pending_flag: 0,
        pending_entry: C2Rust_Unnamed_43 {
            tqe_next: ::core::ptr::null_mut::<control_pane>(),
            tqe_prev: ::core::ptr::null_mut::<*mut control_pane>(),
        },
        blocks: C2Rust_Unnamed_42 {
            tqh_first: ::core::ptr::null_mut::<control_block>(),
            tqh_last: ::core::ptr::null_mut::<*mut control_block>(),
        },
        entry: C2Rust_Unnamed_41 {
            rbe_left: ::core::ptr::null_mut::<control_pane>(),
            rbe_right: ::core::ptr::null_mut::<control_pane>(),
            rbe_parent: ::core::ptr::null_mut::<control_pane>(),
            rbe_color: 0,
        },
    };
    return control_panes_RB_FIND(&raw mut (*cs).panes, &raw mut cp);
}
unsafe extern "C" fn control_add_pane(
    mut c: *mut client,
    mut wp: *mut window_pane,
) -> *mut control_pane {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_get_pane(c, wp);
    if !cp.is_null() {
        return cp;
    }
    cp = xcalloc(1 as size_t, ::core::mem::size_of::<control_pane>()) as *mut control_pane;
    (*cp).pane = (*wp).id.get();
    control_panes_RB_INSERT(&raw mut (*cs).panes, cp);
    memcpy(
        &raw mut (*cp).offset as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
    memcpy(
        &raw mut (*cp).queued as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
    (*cp).blocks.tqh_first = ::core::ptr::null_mut::<control_block>();
    (*cp).blocks.tqh_last = &raw mut (*cp).blocks.tqh_first;
    return cp;
}
unsafe extern "C" fn control_get_window(
    mut c: *mut client,
    mut window: u_int,
) -> *mut control_window {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cw: control_window = control_window {
        window: window,
        sx: 0,
        sy: 0,
        entry: C2Rust_Unnamed_44 {
            rbe_left: ::core::ptr::null_mut::<control_window>(),
            rbe_right: ::core::ptr::null_mut::<control_window>(),
            rbe_parent: ::core::ptr::null_mut::<control_window>(),
            rbe_color: 0,
        },
    };
    if cs.is_null() {
        return ::core::ptr::null_mut::<control_window>();
    }
    return control_windows_RB_FIND(&raw mut (*cs).windows, &raw mut cw);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_set_window_size(
    mut c: *mut client,
    mut window: u_int,
    mut sx: u_int,
    mut sy: u_int,
) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cw: *mut control_window = ::core::ptr::null_mut::<control_window>();
    if cs.is_null() {
        return;
    }
    cw = control_get_window(c, window);
    if cw.is_null() {
        cw = xcalloc(1 as size_t, ::core::mem::size_of::<control_window>()) as *mut control_window;
        (*cw).window = window;
        control_windows_RB_INSERT(&raw mut (*cs).windows, cw);
    }
    (*cw).sx = sx;
    (*cw).sy = sy;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_get_window_size(
    mut c: *mut client,
    mut window: u_int,
    mut sx: *mut u_int,
    mut sy: *mut u_int,
) -> ::core::ffi::c_int {
    let mut cw: *mut control_window = ::core::ptr::null_mut::<control_window>();
    cw = control_get_window(c, window);
    if cw.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    *sx = (*cw).sx;
    *sy = (*cw).sy;
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_clear_window_size(mut c: *mut client, mut window: u_int) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cw: *mut control_window = ::core::ptr::null_mut::<control_window>();
    if cs.is_null() {
        return;
    }
    cw = control_get_window(c, window);
    if !cw.is_null() {
        control_windows_RB_REMOVE(&raw mut (*cs).windows, cw);
        free(cw as *mut ::core::ffi::c_void);
    }
}
unsafe extern "C" fn control_discard_pane(mut c: *mut client, mut cp: *mut control_pane) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cb1: *mut control_block = ::core::ptr::null_mut::<control_block>();
    cb = (*cp).blocks.tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb).entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if !(*cb).entry.tqe_next.is_null() {
            (*(*cb).entry.tqe_next).entry.tqe_prev = (*cb).entry.tqe_prev;
        } else {
            (*cp).blocks.tqh_last = (*cb).entry.tqe_prev;
        }
        *(*cb).entry.tqe_prev = (*cb).entry.tqe_next;
        control_free_block(cs, cb);
        cb = cb1;
    }
}
unsafe extern "C" fn control_window_pane(mut c: *mut client, mut pane: u_int) -> *mut window_pane {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if (*c).session.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    wp = window_pane_find_by_id(PaneId::new(pane));
    if wp.is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    if winlink_find_by_window(&raw mut (*(*c).session).windows, (*wp).window).is_null() {
        return ::core::ptr::null_mut::<window_pane>();
    }
    return wp;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_reset_offsets(mut c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    let mut cp1: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_panes_RB_MINMAX(&raw mut (*cs).panes, RB_NEGINF);
    while !cp.is_null() && {
        cp1 = control_panes_RB_NEXT(cp);
        1 as ::core::ffi::c_int != 0
    } {
        control_discard_pane(c, cp);
        control_panes_RB_REMOVE(&raw mut (*cs).panes, cp);
        free(cp as *mut ::core::ffi::c_void);
        cp = cp1;
    }
    (*cs).pending_list.tqh_first = ::core::ptr::null_mut::<control_pane>();
    (*cs).pending_list.tqh_last = &raw mut (*cs).pending_list.tqh_first;
    (*cs).pending_count = 0 as u_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_pane_offset(
    mut c: *mut client,
    mut wp: *mut window_pane,
    mut off: *mut ::core::ffi::c_int,
) -> *mut window_pane_offset {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    #[cfg(soma_internal_resource_probe)]
    let probe_queue = control_write_queue(cs);
    if (*c).flags & CLIENT_CONTROL_NOOUTPUT as uint64_t != 0 {
        *off = 0 as ::core::ffi::c_int;
        #[cfg(soma_internal_resource_probe)]
        crate::runtime::probe::observe_control_decision(
            (*wp).id.get(),
            (*c).pid,
            probe_queue,
            false,
            crate::runtime::probe::ControlDecisionReason::NoOutput,
        );
        return ::core::ptr::null_mut::<window_pane_offset>();
    }
    cp = control_get_pane(c, wp);
    if cp.is_null() || (*cp).flags & CONTROL_PANE_PAUSED != 0 {
        *off = 0 as ::core::ffi::c_int;
        #[cfg(soma_internal_resource_probe)]
        crate::runtime::probe::observe_control_decision(
            (*wp).id.get(),
            (*c).pid,
            probe_queue,
            false,
            if cp.is_null() {
                crate::runtime::probe::ControlDecisionReason::MissingPane
            } else {
                crate::runtime::probe::ControlDecisionReason::Paused
            },
        );
        return ::core::ptr::null_mut::<window_pane_offset>();
    }
    if (*cp).flags & CONTROL_PANE_OFF != 0 {
        *off = 1 as ::core::ffi::c_int;
        #[cfg(soma_internal_resource_probe)]
        crate::runtime::probe::observe_control_decision(
            (*wp).id.get(),
            (*c).pid,
            probe_queue,
            true,
            crate::runtime::probe::ControlDecisionReason::PaneOff,
        );
        return ::core::ptr::null_mut::<window_pane_offset>();
    }
    *off = (control_write_queue(cs) >= CONTROL_BUFFER_LOW as size_t) as ::core::ffi::c_int;
    #[cfg(soma_internal_resource_probe)]
    crate::runtime::probe::observe_control_decision(
        (*wp).id.get(),
        (*c).pid,
        probe_queue,
        *off != 0,
        if *off != 0 {
            crate::runtime::probe::ControlDecisionReason::QueueThreshold
        } else {
            crate::runtime::probe::ControlDecisionReason::QueueBelowThreshold
        },
    );
    return &raw mut (*cp).offset;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_set_pane_on(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_get_pane(c, wp);
    if !cp.is_null() && (*cp).flags & CONTROL_PANE_OFF != 0 {
        (*cp).flags &= !CONTROL_PANE_OFF;
        memcpy(
            &raw mut (*cp).offset as *mut ::core::ffi::c_void,
            &raw mut (*wp).offset as *const ::core::ffi::c_void,
            ::core::mem::size_of::<window_pane_offset>(),
        );
        memcpy(
            &raw mut (*cp).queued as *mut ::core::ffi::c_void,
            &raw mut (*wp).offset as *const ::core::ffi::c_void,
            ::core::mem::size_of::<window_pane_offset>(),
        );
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_set_pane_off(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_add_pane(c, wp);
    control_discard_pane(c, cp);
    memcpy(
        &raw mut (*cp).offset as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
    memcpy(
        &raw mut (*cp).queued as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
    (*cp).flags |= CONTROL_PANE_OFF;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_continue_pane(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_get_pane(c, wp);
    if !cp.is_null() && (*cp).flags & CONTROL_PANE_PAUSED != 0 {
        (*cp).flags &= !CONTROL_PANE_PAUSED;
        memcpy(
            &raw mut (*cp).offset as *mut ::core::ffi::c_void,
            &raw mut (*wp).offset as *const ::core::ffi::c_void,
            ::core::mem::size_of::<window_pane_offset>(),
        );
        memcpy(
            &raw mut (*cp).queued as *mut ::core::ffi::c_void,
            &raw mut (*wp).offset as *const ::core::ffi::c_void,
            ::core::mem::size_of::<window_pane_offset>(),
        );
        control_notify_fmt(c, |line| write!(line, "%continue %{}", (*wp).id.get()));
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_pause_pane(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_add_pane(c, wp);
    if !(*cp).flags & CONTROL_PANE_PAUSED != 0 {
        (*cp).flags |= CONTROL_PANE_PAUSED;
        control_discard_pane(c, cp);
        control_notify_fmt(c, |line| write!(line, "%pause %{}", (*wp).id.get()));
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_reset_pane(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    if (*c).control_state.is_null() {
        return;
    }
    cp = control_get_pane(c, wp);
    if cp.is_null() {
        return;
    }
    control_discard_pane(c, cp);
    memcpy(
        &raw mut (*cp).offset as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
    memcpy(
        &raw mut (*cp).queued as *mut ::core::ffi::c_void,
        &raw mut (*wp).offset as *const ::core::ffi::c_void,
        ::core::mem::size_of::<window_pane_offset>(),
    );
}
unsafe extern "C" fn control_check_reply_buffer(
    mut c: *mut client,
    mut added: size_t,
) -> ::core::ffi::c_int {
    let mut cs: *mut control_state = (*c).control_state;
    let mut size: size_t = 0;
    if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_DISCARD != 0 {
        return 1 as ::core::ffi::c_int;
    }
    size = control_write_queue(cs);
    size = size.wrapping_add((*cs).queued_reply_bytes);
    size = size.wrapping_add(added);
    if size < CONTROL_MAXIMUM_REPLY_BUFFER as size_t {
        return 0 as ::core::ffi::c_int;
    }
    log_debug(
        b"%s: %s: %zu bytes of replies buffered\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_check_reply_buffer\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        size,
    );
    if !(*c).flags & CLIENT_EXIT as uint64_t != 0 {
        (*c).exit_message = xstrdup(b"too far behind\0".as_ptr() as *const ::core::ffi::c_char);
        (*c).flags |= CLIENT_EXIT as uint64_t;
        control_discard(c);
    }
    (*c).flags = ((*c).flags as ::core::ffi::c_ulonglong | CLIENT_CONTROL_DISCARD) as uint64_t;
    return 1 as ::core::ffi::c_int;
}
/// Bytes one queued reply line costs against the client's reply budget.
///
/// Upstream measured the `xvasprintf` string including its NUL terminator, and
/// `CONTROL_MAXIMUM_REPLY_BUFFER` is calibrated against that, so the extra byte
/// stays in the charge even though the line no longer carries a terminator.
fn control_reply_charge(line: &[u8]) -> size_t {
    line.len().wrapping_add(1) as size_t
}

/// Reclaims the reply line a block carries, leaving the block without one.
unsafe fn control_take_block_line(cb: *mut control_block) -> Option<Vec<u8>> {
    (*cb).line.take().map(OpaqueBox::into_inner)
}

/// Reports a refused allocation the way every control object used to report
/// one, and exits.
///
/// Upstream reached the heap through `xcalloc`, which never returned NULL: it
/// logged the size it could not get and left with status 1. Rust's infallible
/// allocators abort instead, so the control objects take the fallible form and
/// end here, keeping the fixed C tmux's message and exit status.
unsafe fn control_out_of_memory(bytes: usize) -> ! {
    *__errno_location() = ENOMEM;
    fatal(
        b"xcalloc: allocating %zu bytes\0".as_ptr() as *const ::core::ffi::c_char,
        bytes,
    )
}

/// One heap-owned control object, allocated under [`control_out_of_memory`]'s
/// contract.
unsafe fn control_alloc<T>(value: T) -> Box<T> {
    Box::try_new(value).unwrap_or_else(|_| control_out_of_memory(size_of::<T>()))
}

/// The precision `%.*s` may be given for a line of `length` bytes.
///
/// C reads that precision as a signed `int` and ignores a negative one, which
/// would make `printf` run on to a NUL terminator these buffers do not carry.
/// A line too long to express is therefore logged truncated rather than read
/// out of bounds.
fn control_log_precision(length: usize) -> ::core::ffi::c_int {
    length.min(::core::ffi::c_int::MAX as usize) as ::core::ffi::c_int
}

/// Reply payload one control client still owns, and the storage behind it.
///
/// Two buffers are counted, both invisible from the endpoint the client writes
/// to: notifications parked behind an open guard block, and reply lines queued
/// in blocks that have not been flushed. A line is only ever in one of the two,
/// so handing one over from the queue to a block cannot count it twice.
///
/// An output block is deliberately not counted: its `size` names bytes that
/// stay in the pane's own buffer until they are encoded, and the pane already
/// reports them.
#[cfg(any(test, soma_internal_resource_probe))]
unsafe fn control_owned_payload(cs: *mut control_state) -> (usize, usize) {
    let mut bytes = 0;
    let mut storage = 0;
    let mut count = |line: &Vec<u8>| {
        bytes += line.len();
        storage += line.capacity();
    };

    for line in (*cs).deferred.iter() {
        count(line);
    }
    let mut cb = (*cs).all_blocks.tqh_first;
    while !cb.is_null() {
        if let Some(line) = (*cb).line.as_deref() {
            count(line);
        }
        cb = (*cb).all_entry.tqe_next;
    }
    (bytes, storage)
}

/// Reports what the control clients hold themselves, as opposed to what they
/// have already handed to an endpoint.
#[cfg(any(test, soma_internal_resource_probe))]
pub(crate) fn census(io: &mut IoContext<'_>, census: &mut crate::runtime::census::ResourceCensus) {
    // SAFETY: the registry outlives the role, and a registered client keeps its
    // control state until control_finalize clears the pointer; the census runs
    // between turns.
    unsafe {
        let clients = io
            .model_handle()
            .with_registry(|registry| registry.client_pointers());
        for c in clients {
            let cs = (*c).control_state;
            if cs.is_null() {
                continue;
            }
            let (bytes, storage) = control_owned_payload(cs);
            census.add_payload(bytes, storage);
        }
    }
    census.cover(crate::runtime::census::OwnerFamily::Control);
}

/// Appends one block to the client's block list, which is the order every
/// reply and every chunk of pane output leaves in.
///
/// A reply block carries its `line` and no `size`; an output block is the
/// reverse, with `size` naming bytes that stay in the pane's own buffer until
/// they are encoded.
unsafe fn control_append_block(
    cs: *mut control_state,
    size: size_t,
    line: Option<Vec<u8>>,
) -> *mut control_block {
    let line = line.map(|line| {
        OpaqueBox::try_new(line).unwrap_or_else(|_| control_out_of_memory(size_of::<Vec<u8>>()))
    });
    let cb = Box::into_raw(control_alloc(control_block {
        size,
        line,
        t: get_timer(),
        entry: C2Rust_Unnamed_39 {
            tqe_next: ::core::ptr::null_mut::<control_block>(),
            tqe_prev: ::core::ptr::null_mut::<*mut control_block>(),
        },
        all_entry: C2Rust_Unnamed_38 {
            tqe_next: ::core::ptr::null_mut::<control_block>(),
            tqe_prev: (*cs).all_blocks.tqh_last,
        },
    }));
    *(*cs).all_blocks.tqh_last = cb;
    (*cs).all_blocks.tqh_last = &raw mut (*cb).all_entry.tqe_next;
    cb
}

/// Sends one complete reply line, or parks it behind the pane output still
/// queued so the client sees both in the order they were produced.
///
/// The line is owned from here on, so every exit releases it -- including the
/// one where an over-full reply buffer drops it.
unsafe fn control_write_line(c: *mut client, line: Vec<u8>) {
    let cs: *mut control_state = (*c).control_state;
    let charge = control_reply_charge(&line);
    #[cfg(soma_internal_resource_probe)]
    let probe_before = control_write_queue(cs);
    if control_check_reply_buffer(c, charge) != 0 {
        return;
    }
    if (*cs).all_blocks.tqh_first.is_null() {
        log_debug(
            b"%s: %s: writing line: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
            b"control_write_line\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            control_log_precision(line.len()),
            line.as_ptr(),
        );
        control_queue_bytes(cs, &line);
        control_queue_bytes(cs, b"\n");
        #[cfg(soma_internal_resource_probe)]
        crate::runtime::probe::observe_control_queue(
            (*c).pid,
            "control_write_line",
            probe_before,
            control_write_queue(cs),
        );
        control_request_encode(c);
        return;
    }

    log_debug(
        b"%s: %s: storing line: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_write_line\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        control_log_precision(line.len()),
        line.as_ptr(),
    );
    control_append_block(cs, 0 as size_t, Some(line));
    (*cs).queued_reply_bytes = (*cs).queued_reply_bytes.wrapping_add(charge);
    #[cfg(soma_internal_resource_probe)]
    crate::runtime::probe::observe_control_queue(
        (*c).pid,
        "control_write_line",
        probe_before,
        control_write_queue(cs),
    );
    control_request_encode(c);
}
/// Releases the notifications a guard block held back, in the order they were
/// produced.
///
/// The queue is taken first, so a line written from here cannot extend the
/// batch it belongs to; that matches the snapshot upstream's list walk took.
unsafe fn control_flush_deferred(c: *mut client) {
    let cs: *mut control_state = (*c).control_state;
    for line in ::core::mem::take(&mut *(*cs).deferred) {
        control_write_line(c, line);
    }
}

/// Assembles one control line.
///
/// The line ends at its first NUL: `xvasprintf` produced a C string and every
/// sink downstream measured it with `strlen`, so content carrying a NUL is cut
/// there rather than reaching the client. A refused allocation is fatal,
/// because there is no partial line to fall back on; naming `xvasprintf` keeps
/// the report comparable with the fixed C tmux, which failed from there.
fn control_build_line(build: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
    match try_build_bytes(build) {
        Ok(mut line) => {
            line.truncate(c_string_bytes(&line).len());
            line
        }
        Err(_cause) => unsafe { fatal(b"xvasprintf\0".as_ptr() as *const ::core::ffi::c_char) },
    }
}

/// One guard line exactly as the control protocol spells it: the guard word
/// behind a literal `%`, then the command's time, number and flags.
fn control_guard_line(
    guard: &[u8],
    t: ::core::ffi::c_long,
    number: u_int,
    flags: ::core::ffi::c_int,
) -> Vec<u8> {
    control_build_line(|line| {
        line.bytes(b"%");
        line.bytes(guard);
        write!(line, " {t} {number} {flags}");
    })
}

/// Writes a line of command output or error text. This is a sink for arbitrary
/// user-controlled text (command output, capture-pane, error messages), so it
/// must never try to interpret the content: guard tracking is done only in
/// [`control_write_guard`].
pub(crate) unsafe fn control_write_fmt(c: *mut client, build: impl FnOnce(&mut ByteWriter)) {
    if (*c).control_state.is_null() {
        return;
    }
    control_write_line(c, control_build_line(build));
}

/// Writes a `%begin`, `%end` or `%error` guard around a command's output. This
/// is the only place guard lines are produced, so the block depth is maintained
/// here; when the outermost block closes any deferred notifications are flushed
/// after it. `guard` is always one of the fixed strings from `cmdq_guard`, never
/// user text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_write_guard(
    c: *mut client,
    guard: *const ::core::ffi::c_char,
    t: ::core::ffi::c_long,
    number: u_int,
    flags: ::core::ffi::c_int,
) {
    let cs: *mut control_state = (*c).control_state;
    if cs.is_null() {
        return;
    }
    let guard = CStr::from_ptr(guard).to_bytes();
    let opens_block = guard == b"begin";

    if opens_block {
        (*cs).guard_depth += 1;
    }
    control_write_line(c, control_guard_line(guard, t, number, flags));
    if !opens_block && (*cs).guard_depth > 0 as ::core::ffi::c_int {
        (*cs).guard_depth -= 1;
        if (*cs).guard_depth == 0 as ::core::ffi::c_int {
            control_flush_deferred(c);
        }
    }
}

/// Writes a notification line. Notifications must never appear inside a
/// command's `%begin`/`%end` guard block, so if one is open the line waits in
/// the deferred queue until it closes.
pub(crate) unsafe fn control_notify_fmt(c: *mut client, build: impl FnOnce(&mut ByteWriter)) {
    let cs: *mut control_state = (*c).control_state;
    if cs.is_null() {
        return;
    }
    let line = control_build_line(build);
    if (*cs).guard_depth == 0 as ::core::ffi::c_int {
        control_write_line(c, line);
        return;
    }
    log_debug(
        b"%s: %s: deferring notification: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_notify_fmt\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        control_log_precision(line.len()),
        line.as_ptr(),
    );
    // Arm after the line exists so a refused reserve cannot be mistaken for
    // the line buffer or the log formatter running out of memory.
    #[cfg(test)]
    allocation_tests::arm_deferred_reserve_fault();
    if (*cs).deferred.try_reserve(1).is_err() {
        control_out_of_memory(size_of::<Vec<u8>>());
    }
    (*cs).deferred.push_back(line);
}
unsafe extern "C" fn control_check_age(
    mut c: *mut client,
    mut wp: *mut window_pane,
    mut cp: *mut control_pane,
) -> ::core::ffi::c_int {
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut t: uint64_t = 0;
    let mut age: uint64_t = 0;
    cb = (*cp).blocks.tqh_first;
    if cb.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    t = get_timer();
    if (*cb).t >= t {
        return 0 as ::core::ffi::c_int;
    }
    age = t.wrapping_sub((*cb).t);
    log_debug(
        b"%s: %s: %%%u is %llu behind\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_check_age\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*wp).id.get(),
        age as ::core::ffi::c_ulonglong,
    );
    if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_PAUSEAFTER != 0 {
        if age < (*c).pause_age as uint64_t {
            return 0 as ::core::ffi::c_int;
        }
        (*cp).flags |= CONTROL_PANE_PAUSED;
        control_discard_pane(c, cp);
        control_notify_fmt(c, |line| write!(line, "%pause %{}", (*wp).id.get()));
    } else {
        if age < CONTROL_MAXIMUM_AGE as uint64_t {
            return 0 as ::core::ffi::c_int;
        }
        (*c).exit_message = xstrdup(b"too far behind\0".as_ptr() as *const ::core::ffi::c_char);
        (*c).flags |= CLIENT_EXIT as uint64_t;
        control_discard(c);
    }
    return 1 as ::core::ffi::c_int;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_write_output(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut new_size: size_t = 0;
    if winlink_find_by_window(&raw mut (*(*c).session).windows, (*wp).window).is_null() {
        return;
    }
    if (*c).flags & (CONTROL_IGNORE_FLAGS | CLIENT_EXIT) as uint64_t != 0 {
        cp = control_get_pane(c, wp);
        if cp.is_null() {
            return;
        }
    } else {
        cp = control_add_pane(c, wp);
        if (*cp).flags & (CONTROL_PANE_OFF | CONTROL_PANE_PAUSED) == 0 {
            if control_check_age(c, wp, cp) != 0 {
                return;
            }
            window_pane_get_new_data(wp, &raw mut (*cp).queued, &raw mut new_size);
            if new_size == 0 as size_t {
                return;
            }
            window_pane_update_used_data(wp, &raw mut (*cp).queued, new_size);
            cb = control_append_block(cs, new_size, None);
            (*cb).entry.tqe_next = ::core::ptr::null_mut::<control_block>();
            (*cb).entry.tqe_prev = (*cp).blocks.tqh_last;
            *(*cp).blocks.tqh_last = cb;
            (*cp).blocks.tqh_last = &raw mut (*cb).entry.tqe_next;
            log_debug(
                b"%s: %s: new output block of %zu for %%%u\0".as_ptr()
                    as *const ::core::ffi::c_char,
                b"control_write_output\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
                (*cb).size,
                (*wp).id.get(),
            );
            if (*cp).pending_flag == 0 {
                log_debug(
                    b"%s: %s: %%%u now pending\0".as_ptr() as *const ::core::ffi::c_char,
                    b"control_write_output\0".as_ptr() as *const ::core::ffi::c_char,
                    (*c).name,
                    (*wp).id.get(),
                );
                (*cp).pending_entry.tqe_next = ::core::ptr::null_mut::<control_pane>();
                (*cp).pending_entry.tqe_prev = (*cs).pending_list.tqh_last;
                *(*cs).pending_list.tqh_last = cp;
                (*cs).pending_list.tqh_last = &raw mut (*cp).pending_entry.tqe_next;
                (*cp).pending_flag = 1 as ::core::ffi::c_int;
                (*cs).pending_count = (*cs).pending_count.wrapping_add(1);
            }
            control_request_encode(c);
            return;
        }
    }
    log_debug(
        b"%s: %s: ignoring pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_write_output\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*wp).id.get(),
    );
    window_pane_update_used_data(wp, &raw mut (*cp).offset, SIZE_MAX as size_t);
    window_pane_update_used_data(wp, &raw mut (*cp).queued, SIZE_MAX as size_t);
}
unsafe extern "C" fn control_error(
    mut item: *mut cmdq_item,
    mut data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> cmd_retval {
    let mut c: *mut client = cmdq_get_client(item);
    let mut error: *mut ::core::ffi::c_char = data as *mut ::core::ffi::c_char;
    cmdq_guard(
        item,
        b"begin\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    control_write_fmt(c, |line| {
        line.bytes(b"parse error: ");
        line.c_str(error);
    });
    cmdq_guard(
        item,
        b"error\0".as_ptr() as *const ::core::ffi::c_char,
        1 as ::core::ffi::c_int,
    );
    free(error as *mut ::core::ffi::c_void);
    return cmd_retval::CMD_RETURN_NORMAL;
}
unsafe fn control_write_queue(cs: *mut control_state) -> size_t {
    let endpoint = (*cs).write_endpoint.get();
    if endpoint.is_null() {
        0
    } else {
        (*endpoint).pending_write_bytes()
    }
}

unsafe fn control_queue_bytes(cs: *mut control_state, bytes: &[u8]) {
    let endpoint = (*cs).write_endpoint.get();
    if !endpoint.is_null() {
        (*endpoint).write(bytes);
        return;
    }
    let output = (*cs).write_immediate.cast::<ImmediateControlOutput>();
    if !output.is_null() {
        let mut sink: &File = &(*output).file;
        if sink.write_all(bytes).is_err() {
            (*output).failed = true;
        }
    }
}

unsafe fn control_create_write_target(
    fd: OwnedFd,
    model: ModelLink,
) -> (EndpointHandle, *mut ::core::ffi::c_void) {
    if matches!(classify(fd.as_raw_fd()), Ok(FdClass::Immediate(_))) {
        let output = Box::new(ImmediateControlOutput {
            file: Descriptor::owned(File::from(fd)),
            failed: false,
        });
        return (EndpointHandle::NULL, Box::into_raw(output).cast());
    }
    (
        EndpointHandle::new(NativeEndpoint::create(fd, model, false, true)),
        ::core::ptr::null_mut(),
    )
}

// Upstream enabled EV_WRITE and let the low-watermark write callback encode
// more; here encoding runs from the server loop when requested, and again once
// write progress has drained the endpoint to that watermark.
unsafe fn control_request_encode(c: *mut client) {
    let cs = (*c).control_state;
    if !cs.is_null() {
        (*cs).encode_requested = 1;
    }
}

const CONTROL_LIFECYCLE_OPEN_PENDING: ::core::ffi::c_int = 0;
const CONTROL_LIFECYCLE_ACTIVE: ::core::ffi::c_int = 1;
const CONTROL_LIFECYCLE_CLOSE_REQUESTED: ::core::ffi::c_int = 2;
const CONTROL_LIFECYCLE_CLOSING: ::core::ffi::c_int = 3;
const CONTROL_LIFECYCLE_CLOSE_UNOPENED: ::core::ffi::c_int = 4;

unsafe fn unique_control_endpoints(cs: *mut control_state) -> Vec<*mut NativeEndpoint> {
    let read = (*cs).read_endpoint.get();
    let write = (*cs).write_endpoint.get();
    let mut endpoints = Vec::with_capacity(2);
    if !read.is_null() {
        endpoints.push(read);
    }
    if !write.is_null() && write != read {
        endpoints.push(write);
    }
    endpoints
}

pub(crate) unsafe fn control_dispatch() {
    let mut c = server_clients.tqh_first;
    while !c.is_null() {
        let next = (*c).entry.tqe_next;
        let cs = (*c).control_state;
        if !cs.is_null()
            && !(*cs).write_immediate.is_null()
            && (*(*cs).write_immediate.cast::<ImmediateControlOutput>()).failed
        {
            (*c).flags |= CLIENT_EXIT as uint64_t;
        }
        if !cs.is_null() && (*cs).encode_requested != 0 {
            (*cs).encode_requested = 0;
            control_encode(c);
        }
        if !cs.is_null() && (*cs).read_eof_pending != 0 {
            (*cs).read_eof_pending = 0;
            (*c).flags |= CLIENT_EXIT as uint64_t;
        }
        c = next;
    }
}

/// Open and close control endpoints from their owning server turn. Clients
/// remain registered after leaving the active list so endpoint FIFO events can
/// reach the owner until the join set and every terminal fence are consumed.
pub(crate) unsafe fn control_lifecycle_dispatch(io: &mut IoContext<'_>) {
    let client_pointers = io
        .model_handle()
        .with_registry(|registry| registry.client_pointers());
    for c in client_pointers {
        let cs = (*c).control_state;
        if cs.is_null() {
            continue;
        }
        let endpoints = unique_control_endpoints(cs);
        match (*cs).lifecycle {
            CONTROL_LIFECYCLE_OPEN_PENDING => {
                let read = (*cs).read_endpoint.get();
                let write = (*cs).write_endpoint.get();
                for &endpoint in &endpoints {
                    if endpoint == read && read != write && (*cs).read_ready == 0 {
                        continue;
                    }
                    (*endpoint).open(io);
                }
                (*cs).lifecycle = CONTROL_LIFECYCLE_ACTIVE;
                if endpoints
                    .iter()
                    .any(|endpoint| (**endpoint).terminal.is_some())
                {
                    eprintln!("control endpoint open failed");
                    (*c).flags |= CLIENT_EXIT as uint64_t;
                }
            }
            CONTROL_LIFECYCLE_ACTIVE => {
                let read = (*cs).read_endpoint.get();
                let write = (*cs).write_endpoint.get();
                if (*cs).read_ready != 0
                    && !read.is_null()
                    && read != write
                    && (*read).source().is_none()
                {
                    (*read).open(io);
                    if (*read).terminal.is_some() {
                        eprintln!("control endpoint open failed");
                        (*c).flags |= CLIENT_EXIT as uint64_t;
                    }
                }
            }
            CONTROL_LIFECYCLE_CLOSE_REQUESTED
            | CONTROL_LIFECYCLE_CLOSING
            | CONTROL_LIFECYCLE_CLOSE_UNOPENED => {
                let close_unopened = (*cs).lifecycle == CONTROL_LIFECYCLE_CLOSE_UNOPENED;
                let close_endpoints: Vec<_> = endpoints
                    .iter()
                    .copied()
                    .filter(|endpoint| close_unopened || (**endpoint).source().is_some())
                    .collect();
                let result = if (*cs).lifecycle != CONTROL_LIFECYCLE_CLOSING {
                    (*cs).lifecycle = CONTROL_LIFECYCLE_CLOSING;
                    begin_close_set(io, &close_endpoints)
                } else {
                    poll_close_set(io, &close_endpoints)
                };
                match result {
                    Ok(CoreStep::Complete) => control_finalize(c, endpoints),
                    Ok(CoreStep::Pending(_)) => {}
                    Err(error @ EndpointCloseError::ContinuationFailed(_)) => {
                        control_report_close_failure(cs, &error);
                        control_finalize(c, endpoints);
                    }
                    Err(error) => control_report_close_failure(cs, &error),
                }
            }
            _ => unreachable!("invalid control lifecycle"),
        }
    }
}

unsafe fn control_report_close_failure(cs: *mut control_state, error: &EndpointCloseError) {
    if (*cs).close_failure_reported == 0 {
        eprintln!("control endpoint close failed: {error:?}");
        (*cs).close_failure_reported = 1;
    }
}

/// Route an endpoint task event to the control client owning `source`.
pub(crate) unsafe fn control_endpoint_event(
    io: &mut IoContext<'_>,
    source: ResourceEpoch,
    event: JobDriverEvent,
) -> bool {
    let client_pointers = io
        .model_handle()
        .with_registry(|registry| registry.client_pointers());
    for c in client_pointers {
        let cs = (*c).control_state;
        if !cs.is_null() {
            let read = (*cs).read_endpoint.get();
            let write = (*cs).write_endpoint.get();
            let is_read = !read.is_null() && (*read).is_source(source);
            let is_write = !write.is_null() && (*write).is_source(source);
            if is_read || is_write {
                if is_read {
                    (*read).observe(&event);
                }
                if is_write && !std::ptr::eq(read, write) {
                    (*write).observe(&event);
                }
                #[cfg(soma_internal_resource_probe)]
                let observes_probe_snapshot = is_read
                    && matches!(&event, JobDriverEvent::Output { .. })
                    && (*read)
                        .ingress
                        .split_inclusive(|byte| *byte == b'\n')
                        .any(|line| {
                            line.ends_with(b"\n")
                                && crate::runtime::probe::is_snapshot_request(
                                    line.strip_suffix(b"\n").unwrap_or(line),
                                )
                        });
                #[cfg(soma_internal_resource_probe)]
                if observes_probe_snapshot {
                    // The endpoint owns its copy now. Release the transport
                    // carrier before the probe takes a synchronous census so
                    // the observer cannot report its own request as payload.
                    drop(event);
                    control_read_lines(io, c);
                    return true;
                }
                match &event {
                    JobDriverEvent::Output { .. } if is_read => control_read_lines(io, c),
                    JobDriverEvent::Output { .. } => {}
                    JobDriverEvent::WriteProgress { .. } if is_write => {
                        if control_write_queue(cs) <= CONTROL_BUFFER_LOW as size_t {
                            control_encode(c);
                        }
                    }
                    JobDriverEvent::WriteProgress { .. } => {}
                    JobDriverEvent::Terminal { cause, .. } if is_read => {
                        if *cause != JobTerminalCause::Cancelled
                            && (*c).flags & CLIENT_DEAD as uint64_t == 0
                        {
                            (*cs).read_eof_pending = 1;
                        }
                    }
                    JobDriverEvent::Terminal { cause, .. } => {
                        if *cause != JobTerminalCause::Cancelled
                            && (*c).flags & CLIENT_DEAD as uint64_t == 0
                        {
                            (*c).flags |= CLIENT_EXIT as uint64_t;
                        }
                    }
                }
                return true;
            }
        }
    }
    false
}

/// Parse complete lines from the read endpoint (upstream control_read_callback
/// with evbuffer_readln EOL_LF); a trailing partial line stays buffered.
unsafe fn control_read_lines(io: &mut IoContext<'_>, c: *mut client) {
    // Only the cfg-gated resource probe reads the context; keep it borrowed so
    // ordinary builds do not report the parameter as unused.
    let _ = &io;
    let cs = (*c).control_state;
    let read = (*cs).read_endpoint.get();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut error: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut state: *mut cmdq_state = ::core::ptr::null_mut::<cmdq_state>();
    let mut status: cmd_parse_status = cmd_parse_status::CMD_PARSE_ERROR;
    loop {
        let Some(newline) = (*read).ingress.iter().position(|byte| *byte == b'\n') else {
            break;
        };
        let raw: Vec<u8> = (*read).ingress.drain(..=newline).collect();
        let mut text = &raw[..newline];
        if text.ends_with(b"\r") {
            text = &text[..text.len() - 1];
        }
        let mut owned = Vec::with_capacity(text.len() + 1);
        owned.extend_from_slice(text);
        owned.push(0);
        line = xstrdup(owned.as_ptr().cast());
        log_debug(
            b"%s: %s: %s\0".as_ptr() as *const ::core::ffi::c_char,
            b"control_read_callback\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            line,
        );
        if *line as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
            free(line as *mut ::core::ffi::c_void);
            (*c).flags |= CLIENT_EXIT as uint64_t;
            break;
        } else {
            #[cfg(soma_internal_resource_probe)]
            if crate::runtime::probe::is_request(std::ffi::CStr::from_ptr(line).to_bytes()) {
                if crate::runtime::probe::is_snapshot_request(
                    std::ffi::CStr::from_ptr(line).to_bytes(),
                ) && (*read).ingress.is_empty()
                {
                    // An empty observer input buffer is not retained payload.
                    // Release its allocation before taking the snapshot, while
                    // preserving storage that still backs pipelined input.
                    (*read).ingress.shrink_to_fit();
                }
                let response = crate::runtime::probe::handle_request(
                    io,
                    std::ffi::CStr::from_ptr(line).to_bytes(),
                );
                let response = std::ffi::CString::new(response)
                    .expect("internal resource probe response contains NUL");
                control_write_fmt(c, |line| line.bytes(response.as_bytes()));
                free(line as *mut ::core::ffi::c_void);
                continue;
            }
            state = cmdq_new_state(
                ::core::ptr::null_mut::<cmd_find_state>(),
                ::core::ptr::null_mut::<key_event>(),
                CMDQ_STATE_CONTROL,
            );
            status = cmd_parse_and_append(
                line,
                ::core::ptr::null_mut::<cmd_parse_input>(),
                c,
                state,
                &raw mut error,
            );
            if status.0 == cmd_parse_status::CMD_PARSE_ERROR.0 {
                cmdq_append(
                    c,
                    cmdq_get_callback1(
                        b"control_error\0".as_ptr() as *const ::core::ffi::c_char,
                        Some(
                            control_error
                                as unsafe extern "C" fn(
                                    *mut cmdq_item,
                                    *mut ::core::ffi::c_void,
                                    &mut crate::app::driver::IoContext<'_>,
                                )
                                    -> cmd_retval,
                        ),
                        error as *mut ::core::ffi::c_void,
                    ),
                );
            }
            cmdq_free_state(state);
            free(line as *mut ::core::ffi::c_void);
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_all_done(mut c: *mut client) -> ::core::ffi::c_int {
    let mut cs: *mut control_state = (*c).control_state;
    if !(*cs).all_blocks.tqh_first.is_null() {
        return 0 as ::core::ffi::c_int;
    }
    return (control_write_queue(cs) == 0 as size_t) as ::core::ffi::c_int;
}

fn control_wait_exit_line(buffer: &mut Buffer) -> Result<bool, std::collections::TryReserveError> {
    while let Some(line) = buffer.take_line_bytes(evbuffer_eol_style::EVBUFFER_EOL_LF)? {
        if line.is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_wait_exit(mut fd: ::core::ffi::c_int) {
    let mut pfd: pollfd = pollfd {
        fd: 0,
        events: 0,
        revents: 0,
    };
    let mut input = ManuallyDrop::new(File::from_raw_fd(fd));
    let mut buffer = Buffer::new();
    let mut bytes = [0; 8192];
    loop {
        match control_wait_exit_line(&mut buffer) {
            Ok(true) => break,
            Err(_) => fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char),
            Ok(false) => {}
        }

        pfd.fd = fd;
        pfd.events = POLLIN as ::core::ffi::c_short;
        pfd.revents = 0;
        if poll(&raw mut pfd, 1 as nfds_t, INFTIM) == -1 as ::core::ffi::c_int {
            if *__errno_location() != EINTR {
                break;
            }
            continue;
        }

        match input.read(&mut bytes) {
            Ok(0) => break,
            Ok(n) => {
                if buffer.append(&bytes[..n]).is_err() {
                    fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
                }
            }
            Err(error) if matches!(error.raw_os_error(), Some(errno) if errno == EAGAIN || errno == EINTR) =>
            {
                continue;
            }
            Err(_) => break,
        }
    }
}
unsafe extern "C" fn control_flush_all_blocks(mut c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cb1: *mut control_block = ::core::ptr::null_mut::<control_block>();
    #[cfg(soma_internal_resource_probe)]
    let probe_before = control_write_queue(cs);
    cb = (*cs).all_blocks.tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb).all_entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if (*cb).size != 0 as size_t {
            break;
        }
        // Reached only while `size` is zero, which marks a reply block; those
        // always carry a line.
        let line: &Vec<u8> = (*cb).line.as_deref().expect("reply block without a line");
        log_debug(
            b"%s: %s: flushing line: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
            b"control_flush_all_blocks\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            control_log_precision(line.len()),
            line.as_ptr(),
        );
        control_queue_bytes(cs, line);
        control_queue_bytes(cs, b"\n");
        control_free_block(cs, cb);
        cb = cb1;
    }
    #[cfg(soma_internal_resource_probe)]
    crate::runtime::probe::observe_control_queue(
        (*c).pid,
        "control_flush_all_blocks",
        probe_before,
        control_write_queue(cs),
    );
}
fn append_control_output_bytes(message: &mut Vec<u8>, bytes: &[u8]) {
    for &byte in bytes {
        if byte < b' ' || byte == b'\\' {
            message.extend_from_slice(&[
                b'\\',
                b'0' + ((byte >> 6) & 0o7),
                b'0' + ((byte >> 3) & 0o7),
                b'0' + (byte & 0o7),
            ]);
        } else {
            message.push(byte);
        }
    }
}

fn new_control_output_message(pane: u_int, age: uint64_t, extended: bool) -> Vec<u8> {
    let mut message = Vec::new();
    if extended {
        write!(&mut message, "%extended-output %{pane} {age} : ")
            .expect("writing to a byte vector cannot fail");
    } else {
        write!(&mut message, "%output %{pane} ").expect("writing to a byte vector cannot fail");
    }
    message
}

unsafe fn control_append_data(
    mut c: *mut client,
    mut cp: *mut control_pane,
    mut age: uint64_t,
    message: Option<Vec<u8>>,
    mut wp: *mut window_pane,
    mut size: size_t,
) -> Vec<u8> {
    let mut new_data: *mut u_char = ::core::ptr::null_mut::<u_char>();
    let mut new_size: size_t = 0;
    let mut message = message.unwrap_or_else(|| {
        new_control_output_message(
            (*wp).id.get(),
            age,
            (*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_PAUSEAFTER != 0,
        )
    });
    new_data =
        window_pane_get_new_data(wp, &raw mut (*cp).offset, &raw mut new_size) as *mut u_char;
    if new_size < size {
        fatalx(
            b"not enough data: %zu < %zu\0".as_ptr() as *const ::core::ffi::c_char,
            new_size,
            size,
        );
    }
    append_control_output_bytes(&mut message, ::core::slice::from_raw_parts(new_data, size));
    window_pane_update_used_data(wp, &raw mut (*cp).offset, size);
    message
}
unsafe fn control_write_data(mut c: *mut client, mut message: Vec<u8>) {
    let mut cs: *mut control_state = (*c).control_state;
    #[cfg(soma_internal_resource_probe)]
    let probe_before = control_write_queue(cs);
    log_debug(
        b"%s: %s: %.*s\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_write_data\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        control_log_precision(message.len()),
        message.as_ptr(),
    );
    message.push(b'\n');
    control_queue_bytes(cs, &message);
    #[cfg(soma_internal_resource_probe)]
    crate::runtime::probe::observe_control_queue(
        (*c).pid,
        "control_write_data",
        probe_before,
        control_write_queue(cs),
    );
}
unsafe extern "C" fn control_write_pending(
    mut c: *mut client,
    mut cp: *mut control_pane,
    mut limit: size_t,
) -> ::core::ffi::c_int {
    let mut cs: *mut control_state = (*c).control_state;
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut message: Option<Vec<u8>> = None;
    let mut used: size_t = 0 as size_t;
    let mut size: size_t = 0;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cb1: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut age: uint64_t = 0;
    let mut t: uint64_t = get_timer();
    wp = control_window_pane(c, (*cp).pane);
    if wp.is_null() || (*wp).fd == -1 as ::core::ffi::c_int {
        cb = (*cp).blocks.tqh_first;
        while !cb.is_null() && {
            cb1 = (*cb).entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            if !(*cb).entry.tqe_next.is_null() {
                (*(*cb).entry.tqe_next).entry.tqe_prev = (*cb).entry.tqe_prev;
            } else {
                (*cp).blocks.tqh_last = (*cb).entry.tqe_prev;
            }
            *(*cb).entry.tqe_prev = (*cb).entry.tqe_next;
            control_free_block(cs, cb);
            cb = cb1;
        }
        control_flush_all_blocks(c);
        return 0 as ::core::ffi::c_int;
    }
    while used != limit && !(*cp).blocks.tqh_first.is_null() {
        if control_check_age(c, wp, cp) != 0 {
            message = None;
            break;
        } else {
            cb = (*cp).blocks.tqh_first;
            if (*cb).t < t {
                age = t.wrapping_sub((*cb).t);
            } else {
                age = 0 as uint64_t;
            }
            log_debug(
                b"%s: %s: output block %zu (age %llu) for %%%u (used %zu/%zu)\0".as_ptr()
                    as *const ::core::ffi::c_char,
                b"control_write_pending\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
                (*cb).size,
                age as ::core::ffi::c_ulonglong,
                (*cp).pane,
                used,
                limit,
            );
            size = (*cb).size;
            if size > limit.wrapping_sub(used) {
                size = limit.wrapping_sub(used);
            }
            used = used.wrapping_add(size);
            message = Some(control_append_data(c, cp, age, message, wp, size));
            (*cb).size = (*cb).size.wrapping_sub(size);
            if (*cb).size == 0 as size_t {
                if !(*cb).entry.tqe_next.is_null() {
                    (*(*cb).entry.tqe_next).entry.tqe_prev = (*cb).entry.tqe_prev;
                } else {
                    (*cp).blocks.tqh_last = (*cb).entry.tqe_prev;
                }
                *(*cb).entry.tqe_prev = (*cb).entry.tqe_next;
                control_free_block(cs, cb);
                cb = (*cs).all_blocks.tqh_first;
                if !cb.is_null() && (*cb).size == 0 as size_t {
                    if !wp.is_null() {
                        if let Some(message) = message.take() {
                            control_write_data(c, message);
                        }
                    }
                    control_flush_all_blocks(c);
                }
            }
        }
    }
    if let Some(message) = message {
        control_write_data(c, message);
    }
    return !(*cp).blocks.tqh_first.is_null() as ::core::ffi::c_int;
}
/// Encode pending pane output up to CONTROL_BUFFER_HIGH bytes in flight
/// (upstream control_write_callback, minus the EV_WRITE enable/disable).
unsafe fn control_encode(c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    let mut cp1: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    let mut space: size_t = 0;
    let mut limit: size_t = 0;
    if cs.is_null() {
        return;
    }
    control_flush_all_blocks(c);
    while control_write_queue(cs) < CONTROL_BUFFER_HIGH as size_t {
        if (*cs).pending_count == 0 as u_int {
            break;
        }
        space = (CONTROL_BUFFER_HIGH as size_t).wrapping_sub(control_write_queue(cs));
        log_debug(
            b"%s: %s: %zu bytes available, %u panes\0".as_ptr() as *const ::core::ffi::c_char,
            b"control_write_callback\0".as_ptr() as *const ::core::ffi::c_char,
            (*c).name,
            space,
            (*cs).pending_count,
        );
        limit = space
            .wrapping_div((*cs).pending_count as size_t)
            .wrapping_div(3 as size_t);
        if limit < CONTROL_WRITE_MINIMUM as size_t {
            limit = CONTROL_WRITE_MINIMUM as size_t;
        }
        cp = (*cs).pending_list.tqh_first;
        while !cp.is_null() && {
            cp1 = (*cp).pending_entry.tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            if control_write_queue(cs) >= CONTROL_BUFFER_HIGH as size_t {
                break;
            }
            if control_write_pending(c, cp, limit) == 0 {
                if !(*cp).pending_entry.tqe_next.is_null() {
                    (*(*cp).pending_entry.tqe_next).pending_entry.tqe_prev =
                        (*cp).pending_entry.tqe_prev;
                } else {
                    (*cs).pending_list.tqh_last = (*cp).pending_entry.tqe_prev;
                }
                *(*cp).pending_entry.tqe_prev = (*cp).pending_entry.tqe_next;
                (*cp).pending_flag = 0 as ::core::ffi::c_int;
                (*cs).pending_count = (*cs).pending_count.wrapping_sub(1);
            }
            cp = cp1;
        }
    }
}
unsafe extern "C" fn control_sub_change(
    mut change: *mut monitor_change,
    _data: *mut ::core::ffi::c_void,
) {
    let mut c: *mut client = (*change).c;
    let mut s: *mut session = (*change).s;
    let mut wl: *mut winlink = (*change).wl;
    let mut wp: *mut window_pane = (*change).wp;
    control_notify_fmt(c, |line| {
        line.bytes(b"%subscription-changed ");
        line.c_str((*change).name);
        write!(line, " ${} ", (*s).id.get());
        // The target is reported as far as it is known; the unknown parts of a
        // window/pane triple are held open with "-".
        if !wp.is_null() {
            let w: *mut window = (*wp).window as *mut window;
            write!(line, "@{} {} %{}", (*w).id.get(), (*wl).idx, (*wp).id.get());
        } else if !wl.is_null() {
            let w: *mut window = (*wl).window;
            write!(line, "@{} {} -", (*w).id.get(), (*wl).idx);
        } else {
            line.bytes(b"- - -");
        }
        line.bytes(b" : ");
        line.c_str((*change).value);
    });
}
/// Builds one empty control state, owned by the `Box` that produced it and
/// released by [`control_finalize`].
///
/// The two TAILQ heads point back into the allocation, so they can only be
/// linked once the state has its final address; everything else starts at the
/// value upstream's `xcalloc` left behind.
unsafe fn control_state_new() -> *mut control_state {
    let deferred = OpaqueBox::try_new(DeferredLines::new())
        .unwrap_or_else(|_| control_out_of_memory(size_of::<DeferredLines>()));
    let cs = Box::into_raw(control_alloc(control_state {
        panes: control_panes {
            rbh_root: ::core::ptr::null_mut::<control_pane>(),
        },
        windows: control_windows {
            rbh_root: ::core::ptr::null_mut::<control_window>(),
        },
        pending_list: C2Rust_Unnamed_40 {
            tqh_first: ::core::ptr::null_mut::<control_pane>(),
            tqh_last: ::core::ptr::null_mut::<*mut control_pane>(),
        },
        pending_count: 0,
        all_blocks: C2Rust_Unnamed_37 {
            tqh_first: ::core::ptr::null_mut::<control_block>(),
            tqh_last: ::core::ptr::null_mut::<*mut control_block>(),
        },
        queued_reply_bytes: 0 as size_t,
        read_endpoint: EndpointHandle::NULL,
        write_endpoint: EndpointHandle::NULL,
        write_immediate: ::core::ptr::null_mut(),
        encode_requested: 0,
        read_ready: 0,
        read_eof_pending: 0,
        lifecycle: CONTROL_LIFECYCLE_OPEN_PENDING,
        close_failure_reported: 0,
        subs: ::core::ptr::null_mut::<monitor_set>(),
        guard_depth: 0,
        deferred,
    }));
    (*cs).pending_list.tqh_last = &raw mut (*cs).pending_list.tqh_first;
    (*cs).all_blocks.tqh_last = &raw mut (*cs).all_blocks.tqh_first;
    cs
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_start(mut c: *mut client) {
    let mut cs: *mut control_state = ::core::ptr::null_mut::<control_state>();
    let controlcontrol = (*c).flags & CLIENT_CONTROLCONTROL as uint64_t != 0;
    let identified = client_identified(c);
    let stdin = identified.stdin.take();
    let mut stdout = identified.stdout.take();
    if controlcontrol {
        // -CC multiplexes both directions over stdin, so stdout is closed
        // rather than becoming a write target.
        stdout = None;
    }
    cs = control_state_new();
    (*c).control_state = cs;
    (*cs).subs = monitor_create_client(
        c,
        Some(
            control_sub_change
                as unsafe extern "C" fn(*mut monitor_change, *mut ::core::ffi::c_void) -> (),
        ),
        NULL,
    ) as *mut monitor_set;
    let key = (*c).model_key.expect("control client missing model key");
    // Reading is enabled by control_ready (upstream EV_READ enable). The owner
    // pump opens and closes the endpoints that exist. A direction whose
    // descriptor identification never delivered simply has no endpoint, which
    // is what upstream's unpollable -1 amounts to.
    (*cs).read_endpoint = match stdin {
        Some(stdin) => EndpointHandle::new(NativeEndpoint::create(
            stdin.release_ownership(),
            ModelLink::Control(key),
            false,
            true,
        )),
        None => EndpointHandle::NULL,
    };
    if controlcontrol {
        (*cs).write_endpoint = (*cs).read_endpoint;
    } else if let Some(stdout) = stdout {
        ((*cs).write_endpoint, (*cs).write_immediate) =
            control_create_write_target(stdout.release_ownership(), ModelLink::Control(key));
    }
    if controlcontrol {
        control_queue_bytes(cs, b"\x1BP1000p");
    }
    (*cs).lifecycle = CONTROL_LIFECYCLE_OPEN_PENDING;
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_ready(mut c: *mut client) {
    let cs = (*c).control_state;
    (*cs).read_ready = 1;
    let read = (*cs).read_endpoint.get();
    if !read.is_null() {
        (*read).set_read_enabled(true);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_discard(mut c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_panes_RB_MINMAX(&raw mut (*cs).panes, RB_NEGINF);
    while !cp.is_null() {
        control_discard_pane(c, cp);
        cp = control_panes_RB_NEXT(cp);
    }
    let read = (*cs).read_endpoint.get();
    if !read.is_null() {
        (*read).set_read_enabled(false);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_discard_all(mut c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cb1: *mut control_block = ::core::ptr::null_mut::<control_block>();
    control_discard(c);
    cb = (*cs).all_blocks.tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb).all_entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        control_free_block(cs, cb);
        cb = cb1;
    }
    (*cs).queued_reply_bytes = 0 as size_t;
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_stop(mut c: *mut client) {
    let cs: *mut control_state = (*c).control_state;
    if cs.is_null()
        || matches!(
            (*cs).lifecycle,
            CONTROL_LIFECYCLE_CLOSE_REQUESTED
                | CONTROL_LIFECYCLE_CLOSING
                | CONTROL_LIFECYCLE_CLOSE_UNOPENED
        )
    {
        return;
    }
    monitor_destroy((*cs).subs);
    (*cs).subs = ::core::ptr::null_mut();
    (*cs).encode_requested = 0;
    let read = (*cs).read_endpoint.get();
    if !read.is_null() {
        (*read).set_read_enabled(false);
    }
    (*cs).lifecycle = if (*cs).lifecycle == CONTROL_LIFECYCLE_OPEN_PENDING {
        CONTROL_LIFECYCLE_CLOSE_UNOPENED
    } else {
        CONTROL_LIFECYCLE_CLOSE_REQUESTED
    };
}

unsafe fn control_finalize(c: *mut client, endpoints: Vec<*mut NativeEndpoint>) {
    let cs: *mut control_state = (*c).control_state;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cb1: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cw: *mut control_window = ::core::ptr::null_mut::<control_window>();
    let mut cw1: *mut control_window = ::core::ptr::null_mut::<control_window>();
    if cs.is_null() {
        return;
    }
    let immediate = (*cs).write_immediate.cast::<ImmediateControlOutput>();
    if !(*cs).subs.is_null() {
        monitor_destroy((*cs).subs);
    }
    (*cs).read_endpoint = EndpointHandle::NULL;
    (*cs).write_endpoint = EndpointHandle::NULL;
    control_reset_offsets(c);
    cw = control_windows_RB_MINMAX(&raw mut (*cs).windows, RB_NEGINF);
    while !cw.is_null() && {
        cw1 = control_windows_RB_NEXT(cw);
        1 as ::core::ffi::c_int != 0
    } {
        control_windows_RB_REMOVE(&raw mut (*cs).windows, cw);
        free(cw as *mut ::core::ffi::c_void);
        cw = cw1;
    }
    cb = (*cs).all_blocks.tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb).all_entry.tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        control_free_block(cs, cb);
        cb = cb1;
    }
    (*c).control_state = ::core::ptr::null_mut::<control_state>();
    // Releases the state and, with it, the notifications that were still
    // waiting on a guard block when the client died.
    drop(Box::from_raw(cs));
    if !immediate.is_null() {
        drop(Box::from_raw(immediate));
    }
    for endpoint in endpoints {
        drop(Box::from_raw(endpoint));
    }
    server_client_control_closed(c);
}

#[cfg(test)]
#[path = "allocation_tests.rs"]
mod allocation_tests;
#[cfg(test)]
#[path = "bytes_tests.rs"]
mod bytes_tests;
#[cfg(test)]
#[path = "immediate_output_tests.rs"]
mod immediate_output_tests;
#[cfg(test)]
#[path = "line_tests.rs"]
mod line_tests;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_add_sub(
    mut c: *mut client,
    mut name: *const ::core::ffi::c_char,
    mut r#type: monitor_type,
    mut id: ::core::ffi::c_int,
    mut format: *const ::core::ffi::c_char,
) {
    let mut cs: *mut control_state = (*c).control_state;
    monitor_add((*cs).subs, name, r#type, id, format, MONITOR_NOTIFY_INITIAL);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_remove_sub(
    mut c: *mut client,
    mut name: *const ::core::ffi::c_char,
) {
    let mut cs: *mut control_state = (*c).control_state;
    monitor_remove((*cs).subs, name);
}
