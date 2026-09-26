pub mod notify;

use crate::app::log::{fatal, fatalx, log_debug};
use crate::app::server::clients as server_clients;
pub use crate::app::server_client::{client, key_event};
use crate::app::server_client::{client_identified, server_client_control_closed};
use crate::app::tmux::get_timer;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_parse::cmd_parse_and_append;
pub use crate::command::cmd_parse::cmd_parse_input;
use crate::command::cmd_queue::cmdq_get_callback1;
use crate::command::cmd_queue::{
    QueueStateFlags, cmdq_append, cmdq_free_state, cmdq_get_client, cmdq_guard, cmdq_new_state,
};
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use crate::platform::libc_bindings::{__errno_location, ENOMEM, free, memcpy, poll};
use crate::platform::opaque::OpaqueBox;
use crate::platform::xmalloc::xstrdup;
use std::collections::VecDeque;
use std::ffi::CStr;

use crate::command::cmd::{CmdFlow, CmdResult};
pub use crate::command::cmd_queue::cmdq_item;
use crate::mux::PaneId;
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, window_pane_offset, winlink};
use crate::mux::window::{
    window_pane_find_by_id, window_pane_get_new_data, window_pane_update_used_data, winlink_find_by_window,
};

use crate::app::core::CoreHandle;
pub use crate::command::cmd_queue::cmdq_state;
use crate::events::monitor::{monitor_add, monitor_create_client, monitor_destroy, monitor_remove};
pub use crate::events::monitor::{monitor_change, monitor_type};
use crate::mux::model::MonitorKey;

use std::fs::File;
use std::io::{Read, Write};
use std::mem::ManuallyDrop;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use crate::app::driver::{CoreStep, IoContext};
use crate::app::endpoint::{
    EndpointCloseError, EndpointEvent, EndpointHandle, NativeEndpoint, begin_close_set, poll_close_set,
};
pub use crate::platform::libc_bindings::{nfds_t, pollfd, size_t, u_char, u_int, uint64_t};
use crate::runtime::buffer::Buffer;
pub use crate::runtime::evbuffer_eol_style;
use crate::runtime::fd::{FdClass, classify};
use crate::runtime::flow::ResourceEpoch;
use crate::runtime::io::ModelLink;
use crate::runtime::witness::Descriptor;
#[repr(C)]
pub struct control_state {
    panes: OpaqueBox<ControlPanes>,
    windows: OpaqueBox<ControlWindows>,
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
    /// The monitor set this client's `%subscribe` requests go through, taken
    /// when it is torn down so no later teardown destroys it twice.
    subs: Option<MonitorKey>,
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
pub struct control_window {
    pub window: u_int,
    pub sx: u_int,
    pub sy: u_int,
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{EAGAIN, EINTR, INFTIM, POLLIN, SIZE_MAX};
pub const CLIENT_EXIT: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
pub const CLIENT_SUSPENDED: ::core::ffi::c_int = 0x40 as ::core::ffi::c_int;
pub const CLIENT_DEAD: ::core::ffi::c_int = 0x200 as ::core::ffi::c_int;
pub const CLIENT_CONTROLCONTROL: ::core::ffi::c_int = 0x4000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL_NOOUTPUT: ::core::ffi::c_int = 0x4000000 as ::core::ffi::c_int;
pub const CLIENT_CONTROL_PAUSEAFTER: ::core::ffi::c_ulonglong = 0x100000000 as ::core::ffi::c_ulonglong;
pub const CLIENT_CONTROL_DISCARD: ::core::ffi::c_ulonglong = 0x1000000000 as ::core::ffi::c_ulonglong;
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
pub const CONTROL_IGNORE_FLAGS: ::core::ffi::c_int = CLIENT_CONTROL_NOOUTPUT | CLIENT_UNATTACHEDFLAGS;

/// The id a control object is registered under.
///
/// The id stays in the object, as it was upstream, so a registry never holds a
/// second copy of it that could disagree.
trait ControlId {
    fn control_id(&self) -> u_int;
}

impl ControlId for Box<control_pane> {
    fn control_id(&self) -> u_int {
        self.pane
    }
}

impl ControlId for control_window {
    fn control_id(&self) -> u_int {
        self.window
    }
}

/// The control objects one client owns, in id order.
///
/// Upstream embedded an RB node in each object, so a pane belonged to the
/// client's tree and to its intrusive lists at the same time and was released
/// by hand. Here the registry is the only owner: everything else holds a
/// borrow that lasts the turn it was taken in.
///
/// Id order is what the discard and teardown walks used to get from the tree,
/// and nothing beyond those walks depends on it. Entries are therefore kept
/// sorted, which also keeps lookups logarithmic. Growth goes through
/// `try_reserve` so a refused registry is reported by
/// [`control_out_of_memory`] rather than aborting inside the allocator.
struct ControlRegistry<T> {
    entries: Vec<T>,
}

impl<T: ControlId> ControlRegistry<T> {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    fn slot(&self, id: u_int) -> Result<usize, usize> {
        self.entries
            .binary_search_by_key(&id, T::control_id)
    }

    fn get(&mut self, id: u_int) -> Option<&mut T> {
        let slot = self
            .slot(id)
            .ok()?;
        self.entries
            .get_mut(slot)
    }

    fn nth(&mut self, index: usize) -> Option<&mut T> {
        self.entries
            .get_mut(index)
    }

    /// Takes ownership of `value` under its own id.
    ///
    /// An id that is already registered keeps the entry it has, which is the
    /// one returned: replacing it would orphan the object the client's
    /// intrusive lists still point at.
    fn register(&mut self, value: T) -> &mut T {
        let slot = match self.slot(value.control_id()) {
            Ok(slot) => slot,
            Err(slot) => {
                if self
                    .entries
                    .try_reserve(1)
                    .is_err()
                {
                    // SAFETY: reporting the refusal only reaches the log and
                    // exits; it never returns to this borrow.
                    unsafe { control_out_of_memory(size_of::<T>()) };
                }
                self.entries
                    .insert(slot, value);
                slot
            }
        };
        &mut self.entries[slot]
    }

    /// Releases the entry held under `id`, if there is one.
    fn forget(&mut self, id: u_int) {
        if let Ok(slot) = self.slot(id) {
            drop(
                self.entries
                    .remove(slot),
            );
        }
    }

    /// Hands every entry to the caller and leaves the registry empty, so the
    /// objects can be taken apart in a definite order before they are released.
    fn take_all(&mut self) -> Vec<T> {
        ::core::mem::take(&mut self.entries)
    }
}

/// The two registries a `control_state` owns. Both are native values with no C
/// layout, held behind [`OpaqueBox`] for the same reason [`DeferredLines`] is.
type ControlPanes = ControlRegistry<Box<control_pane>>;
type ControlWindows = ControlRegistry<control_window>;

/// The pane `pane` is registered under, or null when the client has recorded
/// none. The pointer borrows from the registry, which owns the pane until the
/// client releases it.
unsafe fn control_find_pane(cs: *mut control_state, pane: u_int) -> *mut control_pane {
    match (*cs)
        .panes
        .get(pane)
    {
        Some(cp) => &raw mut **cp,
        None => ::core::ptr::null_mut(),
    }
}

/// The pane in `index` position of the client's registry, in id order. Walking
/// by position keeps no borrow of the registry across the body of the walk.
unsafe fn control_pane_at(cs: *mut control_state, index: usize) -> Option<*mut control_pane> {
    (*cs)
        .panes
        .nth(index)
        .map(|cp| &raw mut **cp)
}

unsafe extern "C" fn control_free_block(mut cs: *mut control_state, mut cb: *mut control_block) {
    let line = control_take_block_line(cb);
    // A block still holding an unwritten reply gives its charge back; a
    // partially written one already had `size` decremented to zero elsewhere,
    // so only a whole line is ever refunded.
    if let Some(line) = line.filter(|_| (*cb).size == 0 as size_t) {
        let size = control_reply_charge(&line);
        if (*cs).queued_reply_bytes > size {
            (*cs).queued_reply_bytes = (*cs)
                .queued_reply_bytes
                .wrapping_sub(size);
        } else {
            (*cs).queued_reply_bytes = 0 as size_t;
        }
    }
    if !(*cb)
        .all_entry
        .tqe_next
        .is_null()
    {
        (*(*cb)
            .all_entry
            .tqe_next)
            .all_entry
            .tqe_prev = (*cb)
            .all_entry
            .tqe_prev;
    } else {
        (*cs)
            .all_blocks
            .tqh_last = (*cb)
            .all_entry
            .tqe_prev;
    }
    *(*cb)
        .all_entry
        .tqe_prev = (*cb)
        .all_entry
        .tqe_next;
    drop(Box::from_raw(cb));
}
unsafe extern "C" fn control_get_pane(mut c: *mut client, mut wp: *mut window_pane) -> *mut control_pane {
    return control_find_pane(
        (*c).control_state,
        (*wp)
            .id
            .get(),
    );
}
unsafe extern "C" fn control_add_pane(mut c: *mut client, mut wp: *mut window_pane) -> *mut control_pane {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_get_pane(c, wp);
    if !cp.is_null() {
        return cp;
    }
    // Both offsets start where the pane has already been read to, so the
    // client is only told about output produced from here on.
    let mut pane = control_alloc(control_pane {
        pane: (*wp)
            .id
            .get(),
        offset: (*wp).offset,
        queued: (*wp).offset,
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
    });
    // The block list is headed inside the pane, so it can only be linked once
    // the pane sits at the address it will keep for the rest of its life.
    pane.blocks
        .tqh_last = &raw mut pane
        .blocks
        .tqh_first;
    return &raw mut **(*cs)
        .panes
        .register(pane);
}
unsafe extern "C" fn control_get_window(mut c: *mut client, mut window: u_int) -> *mut control_window {
    let mut cs: *mut control_state = (*c).control_state;
    if cs.is_null() {
        return ::core::ptr::null_mut::<control_window>();
    }
    return match (*cs)
        .windows
        .get(window)
    {
        Some(cw) => &raw mut *cw,
        None => ::core::ptr::null_mut::<control_window>(),
    };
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
        cw = &raw mut *(*cs)
            .windows
            .register(control_window {
                window,
                sx: 0,
                sy: 0,
            });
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
    if cs.is_null() {
        return;
    }
    (*cs)
        .windows
        .forget(window);
}
unsafe extern "C" fn control_discard_pane(mut c: *mut client, mut cp: *mut control_pane) {
    let mut cs: *mut control_state = (*c).control_state;
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut cb1: *mut control_block = ::core::ptr::null_mut::<control_block>();
    cb = (*cp)
        .blocks
        .tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb)
            .entry
            .tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if !(*cb)
            .entry
            .tqe_next
            .is_null()
        {
            (*(*cb)
                .entry
                .tqe_next)
                .entry
                .tqe_prev = (*cb)
                .entry
                .tqe_prev;
        } else {
            (*cp)
                .blocks
                .tqh_last = (*cb)
                .entry
                .tqe_prev;
        }
        *(*cb)
            .entry
            .tqe_prev = (*cb)
            .entry
            .tqe_next;
        control_free_block(cs, cb);
        cb = cb1;
    }
}
unsafe extern "C" fn control_window_pane(mut c: *mut client, mut pane: u_int) -> *mut window_pane {
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    if (*c)
        .session
        .is_null()
    {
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
    // A pane's blocks are linked into the client's all-blocks list as well, and
    // they are headed inside the pane, so each pane's blocks are unlinked and
    // charged back before that pane is released.
    for mut pane in (*cs)
        .panes
        .take_all()
    {
        control_discard_pane(c, &raw mut *pane);
    }
    (*cs)
        .pending_list
        .tqh_first = ::core::ptr::null_mut::<control_pane>();
    (*cs)
        .pending_list
        .tqh_last = &raw mut (*cs)
        .pending_list
        .tqh_first;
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
            (*wp)
                .id
                .get(),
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
            (*wp)
                .id
                .get(),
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
            (*wp)
                .id
                .get(),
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
        (*wp)
            .id
            .get(),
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
        control_notify_fmt(c, |line| {
            write!(
                line,
                "%continue %{}",
                (*wp)
                    .id
                    .get()
            )
        });
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_pause_pane(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    cp = control_add_pane(c, wp);
    if !(*cp).flags & CONTROL_PANE_PAUSED != 0 {
        (*cp).flags |= CONTROL_PANE_PAUSED;
        control_discard_pane(c, cp);
        control_notify_fmt(c, |line| {
            write!(
                line,
                "%pause %{}",
                (*wp)
                    .id
                    .get()
            )
        });
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_reset_pane(mut c: *mut client, mut wp: *mut window_pane) {
    let mut cp: *mut control_pane = ::core::ptr::null_mut::<control_pane>();
    if (*c)
        .control_state
        .is_null()
    {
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
unsafe extern "C" fn control_check_reply_buffer(mut c: *mut client, mut added: size_t) -> ::core::ffi::c_int {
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
    line.len()
        .wrapping_add(1) as size_t
}

/// Reclaims the reply line a block carries, leaving the block without one.
unsafe fn control_take_block_line(cb: *mut control_block) -> Option<Vec<u8>> {
    (*cb)
        .line
        .take()
        .map(OpaqueBox::into_inner)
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
    fatal(b"xcalloc: allocating %zu bytes\0".as_ptr() as *const ::core::ffi::c_char, bytes)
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

    for line in (*cs)
        .deferred
        .iter()
    {
        count(line);
    }
    let mut cb = (*cs)
        .all_blocks
        .tqh_first;
    while !cb.is_null() {
        if let Some(line) = (*cb)
            .line
            .as_deref()
        {
            count(line);
        }
        cb = (*cb)
            .all_entry
            .tqe_next;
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
    let line = line
        .map(|line| OpaqueBox::try_new(line).unwrap_or_else(|_| control_out_of_memory(size_of::<Vec<u8>>())));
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
            tqe_prev: (*cs)
                .all_blocks
                .tqh_last,
        },
    }));
    *(*cs)
        .all_blocks
        .tqh_last = cb;
    (*cs)
        .all_blocks
        .tqh_last = &raw mut (*cb)
        .all_entry
        .tqe_next;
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
    if (*cs)
        .all_blocks
        .tqh_first
        .is_null()
    {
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
    (*cs).queued_reply_bytes = (*cs)
        .queued_reply_bytes
        .wrapping_add(charge);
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
    if (*c)
        .control_state
        .is_null()
    {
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
    tests::allocation::arm_deferred_reserve_fault();
    if (*cs)
        .deferred
        .try_reserve(1)
        .is_err()
    {
        control_out_of_memory(size_of::<Vec<u8>>());
    }
    (*cs)
        .deferred
        .push_back(line);
}
unsafe extern "C" fn control_check_age(
    mut c: *mut client,
    mut wp: *mut window_pane,
    mut cp: *mut control_pane,
) -> ::core::ffi::c_int {
    let mut cb: *mut control_block = ::core::ptr::null_mut::<control_block>();
    let mut t: uint64_t = 0;
    let mut age: uint64_t = 0;
    cb = (*cp)
        .blocks
        .tqh_first;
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
        (*wp)
            .id
            .get(),
        age as ::core::ffi::c_ulonglong,
    );
    if (*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_PAUSEAFTER != 0 {
        if age < (*c).pause_age as uint64_t {
            return 0 as ::core::ffi::c_int;
        }
        (*cp).flags |= CONTROL_PANE_PAUSED;
        control_discard_pane(c, cp);
        control_notify_fmt(c, |line| {
            write!(
                line,
                "%pause %{}",
                (*wp)
                    .id
                    .get()
            )
        });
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
            (*cb)
                .entry
                .tqe_next = ::core::ptr::null_mut::<control_block>();
            (*cb)
                .entry
                .tqe_prev = (*cp)
                .blocks
                .tqh_last;
            *(*cp)
                .blocks
                .tqh_last = cb;
            (*cp)
                .blocks
                .tqh_last = &raw mut (*cb)
                .entry
                .tqe_next;
            log_debug(
                b"%s: %s: new output block of %zu for %%%u\0".as_ptr() as *const ::core::ffi::c_char,
                b"control_write_output\0".as_ptr() as *const ::core::ffi::c_char,
                (*c).name,
                (*cb).size,
                (*wp)
                    .id
                    .get(),
            );
            if (*cp).pending_flag == 0 {
                log_debug(
                    b"%s: %s: %%%u now pending\0".as_ptr() as *const ::core::ffi::c_char,
                    b"control_write_output\0".as_ptr() as *const ::core::ffi::c_char,
                    (*c).name,
                    (*wp)
                        .id
                        .get(),
                );
                (*cp)
                    .pending_entry
                    .tqe_next = ::core::ptr::null_mut::<control_pane>();
                (*cp)
                    .pending_entry
                    .tqe_prev = (*cs)
                    .pending_list
                    .tqh_last;
                *(*cs)
                    .pending_list
                    .tqh_last = cp;
                (*cs)
                    .pending_list
                    .tqh_last = &raw mut (*cp)
                    .pending_entry
                    .tqe_next;
                (*cp).pending_flag = 1 as ::core::ffi::c_int;
                (*cs).pending_count = (*cs)
                    .pending_count
                    .wrapping_add(1);
            }
            control_request_encode(c);
            return;
        }
    }
    log_debug(
        b"%s: %s: ignoring pane %%%u\0".as_ptr() as *const ::core::ffi::c_char,
        b"control_write_output\0".as_ptr() as *const ::core::ffi::c_char,
        (*c).name,
        (*wp)
            .id
            .get(),
    );
    window_pane_update_used_data(wp, &raw mut (*cp).offset, SIZE_MAX as size_t);
    window_pane_update_used_data(wp, &raw mut (*cp).queued, SIZE_MAX as size_t);
}
unsafe fn control_error(
    mut item: *mut cmdq_item,
    mut data: *mut ::core::ffi::c_void,
    _io: &mut crate::app::driver::IoContext<'_>,
) -> CmdResult {
    let mut c: *mut client = cmdq_get_client(item);
    let mut error: *mut ::core::ffi::c_char = data as *mut ::core::ffi::c_char;
    cmdq_guard(item, b"begin\0".as_ptr() as *const ::core::ffi::c_char, 1 as ::core::ffi::c_int);
    control_write_fmt(c, |line| {
        line.bytes(b"parse error: ");
        line.c_str(error);
    });
    cmdq_guard(item, b"error\0".as_ptr() as *const ::core::ffi::c_char, 1 as ::core::ffi::c_int);
    free(error as *mut ::core::ffi::c_void);
    return Ok(CmdFlow::Normal);
}
unsafe fn control_write_queue(cs: *mut control_state) -> size_t {
    let endpoint = (*cs)
        .write_endpoint
        .get();
    if endpoint.is_null() {
        0
    } else {
        (*endpoint).pending_write_bytes()
    }
}

unsafe fn control_queue_bytes(cs: *mut control_state, bytes: &[u8]) {
    let endpoint = (*cs)
        .write_endpoint
        .get();
    if !endpoint.is_null() {
        (*endpoint).write(bytes);
        return;
    }
    let output = (*cs)
        .write_immediate
        .cast::<ImmediateControlOutput>();
    if !output.is_null() {
        let mut sink: &File = &(*output).file;
        if sink
            .write_all(bytes)
            .is_err()
        {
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
    (EndpointHandle::new(NativeEndpoint::create(fd, model, false, true)), ::core::ptr::null_mut())
}

// Upstream enabled EV_WRITE and let the low-watermark write callback encode
// more. libevent only calls back once the descriptor is writable or a write
// has drained the queue, so an endpoint is asked for exactly that: its write
// progress runs the encode. An immediate target is always writable, so its
// encode runs from the server loop.
unsafe fn control_request_encode(c: *mut client) {
    let cs = (*c).control_state;
    if cs.is_null() {
        return;
    }
    let endpoint = (*cs)
        .write_endpoint
        .get();
    if endpoint.is_null() {
        (*cs).encode_requested = 1;
    } else {
        (*endpoint).request_writable();
    }
}

/// When upstream's write callback would run: libevent called it only with the
/// output buffer at or below CONTROL_BUFFER_LOW. Topping up a fuller queue
/// keeps it near CONTROL_BUFFER_HIGH, moves a pane's oldest blocks out before
/// their age is checked, and delays or skips `%pause`.
unsafe fn control_encode_at_low_watermark(c: *mut client) {
    if control_write_queue((*c).control_state) <= CONTROL_BUFFER_LOW as size_t {
        control_encode(c);
    }
}

const CONTROL_LIFECYCLE_OPEN_PENDING: ::core::ffi::c_int = 0;
const CONTROL_LIFECYCLE_ACTIVE: ::core::ffi::c_int = 1;
const CONTROL_LIFECYCLE_CLOSE_REQUESTED: ::core::ffi::c_int = 2;
const CONTROL_LIFECYCLE_CLOSING: ::core::ffi::c_int = 3;
const CONTROL_LIFECYCLE_CLOSE_UNOPENED: ::core::ffi::c_int = 4;

unsafe fn unique_control_endpoints(cs: *mut control_state) -> Vec<*mut NativeEndpoint> {
    let read = (*cs)
        .read_endpoint
        .get();
    let write = (*cs)
        .write_endpoint
        .get();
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
        let next = (*c)
            .entry
            .tqe_next;
        let cs = (*c).control_state;
        if !cs.is_null()
            && !(*cs)
                .write_immediate
                .is_null()
            && (*(*cs)
                .write_immediate
                .cast::<ImmediateControlOutput>())
            .failed
        {
            (*c).flags |= CLIENT_EXIT as uint64_t;
        }
        if !cs.is_null() && (*cs).encode_requested != 0 {
            (*cs).encode_requested = 0;
            control_encode_at_low_watermark(c);
        }
        if !cs.is_null() && (*cs).read_eof_pending != 0 {
            (*cs).read_eof_pending = 0;
            (*c).flags |= CLIENT_EXIT as uint64_t;
        }
        c = next;
    }
}

/// Open and close control endpoints from their owning server turn. Clients
/// remain registered after leaving the active list until every endpoint root
/// of theirs is retired.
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
                let read = (*cs)
                    .read_endpoint
                    .get();
                let write = (*cs)
                    .write_endpoint
                    .get();
                for &endpoint in &endpoints {
                    if endpoint == read && read != write && (*cs).read_ready == 0 {
                        continue;
                    }
                    (*endpoint).open(io);
                }
                (*cs).lifecycle = CONTROL_LIFECYCLE_ACTIVE;
                if endpoints
                    .iter()
                    .any(|endpoint| {
                        (**endpoint)
                            .terminal
                            .is_some()
                    })
                {
                    eprintln!("control endpoint open failed");
                    (*c).flags |= CLIENT_EXIT as uint64_t;
                }
            }
            CONTROL_LIFECYCLE_ACTIVE => {
                let read = (*cs)
                    .read_endpoint
                    .get();
                let write = (*cs)
                    .write_endpoint
                    .get();
                if (*cs).read_ready != 0
                    && !read.is_null()
                    && read != write
                    && (*read)
                        .source()
                        .is_none()
                {
                    (*read).open(io);
                    if (*read)
                        .terminal
                        .is_some()
                    {
                        eprintln!("control endpoint open failed");
                        (*c).flags |= CLIENT_EXIT as uint64_t;
                    }
                }
            }
            CONTROL_LIFECYCLE_CLOSE_REQUESTED | CONTROL_LIFECYCLE_CLOSING | CONTROL_LIFECYCLE_CLOSE_UNOPENED => {
                let close_unopened = (*cs).lifecycle == CONTROL_LIFECYCLE_CLOSE_UNOPENED;
                let close_endpoints: Vec<_> = endpoints
                    .iter()
                    .copied()
                    .filter(|endpoint| {
                        close_unopened
                            || (**endpoint)
                                .source()
                                .is_some()
                    })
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

/// Route an endpoint event to the control client owning `source`.
pub(crate) unsafe fn control_endpoint_event(
    io: &mut IoContext<'_>,
    source: ResourceEpoch,
    event: &EndpointEvent,
) -> bool {
    let client_pointers = io
        .model_handle()
        .with_registry(|registry| registry.client_pointers());
    for c in client_pointers {
        let cs = (*c).control_state;
        if !cs.is_null() {
            let read = (*cs)
                .read_endpoint
                .get();
            let write = (*cs)
                .write_endpoint
                .get();
            let is_read = !read.is_null() && (*read).is_source(source);
            let is_write = !write.is_null() && (*write).is_source(source);
            if is_read || is_write {
                match event {
                    EndpointEvent::Output if is_read => control_read_lines(io, c),
                    EndpointEvent::Output => {}
                    EndpointEvent::WriteProgress {
                        ..
                    } if is_write => {
                        control_encode_at_low_watermark(c);
                    }
                    EndpointEvent::WriteProgress {
                        ..
                    } => {}
                    EndpointEvent::Terminal {
                        ..
                    } if is_read => {
                        if (*c).flags & CLIENT_DEAD as uint64_t == 0 {
                            (*cs).read_eof_pending = 1;
                        }
                    }
                    EndpointEvent::Terminal {
                        ..
                    } => {
                        if (*c).flags & CLIENT_DEAD as uint64_t == 0 {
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
    let read = (*cs)
        .read_endpoint
        .get();
    let mut line: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut state: *mut cmdq_state = ::core::ptr::null_mut::<cmdq_state>();
    loop {
        let Some(newline) = (*read)
            .ingress
            .iter()
            .position(|byte| *byte == b'\n')
        else {
            break;
        };
        let raw: Vec<u8> = (*read)
            .ingress
            .drain(..=newline)
            .collect();
        let mut text = &raw[..newline];
        if text.ends_with(b"\r") {
            text = &text[..text.len() - 1];
        }
        let mut owned = Vec::with_capacity(text.len() + 1);
        owned.extend_from_slice(text);
        owned.push(0);
        line = xstrdup(
            owned
                .as_ptr()
                .cast(),
        );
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
                if crate::runtime::probe::is_snapshot_request(std::ffi::CStr::from_ptr(line).to_bytes())
                    && (*read)
                        .ingress
                        .is_empty()
                {
                    // An empty observer input buffer is not retained payload.
                    // Release its allocation before taking the snapshot, while
                    // preserving storage that still backs pipelined input.
                    (*read)
                        .ingress
                        .shrink_to_fit();
                }
                let response =
                    crate::runtime::probe::handle_request(io, std::ffi::CStr::from_ptr(line).to_bytes());
                let response =
                    std::ffi::CString::new(response).expect("internal resource probe response contains NUL");
                control_write_fmt(c, |line| line.bytes(response.as_bytes()));
                free(line as *mut ::core::ffi::c_void);
                continue;
            }
            state = cmdq_new_state(
                ::core::ptr::null_mut::<cmd_find_state>(),
                ::core::ptr::null_mut::<key_event>(),
                QueueStateFlags::CONTROL,
            );
            if let Err(error) = cmd_parse_and_append(line, ::core::ptr::null_mut::<cmd_parse_input>(), c, state)
            {
                // `control_error` frees the message with the item.
                cmdq_append(
                    c,
                    cmdq_get_callback1(
                        b"control_error\0".as_ptr() as *const ::core::ffi::c_char,
                        control_error,
                        xstrdup(
                            error
                                .message()
                                .as_ptr(),
                        ) as *mut ::core::ffi::c_void,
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
    if !(*cs)
        .all_blocks
        .tqh_first
        .is_null()
    {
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
                if buffer
                    .append(&bytes[..n])
                    .is_err()
                {
                    fatalx(b"out of memory\0".as_ptr() as *const ::core::ffi::c_char);
                }
            }
            Err(error) if matches!(error.raw_os_error(), Some(errno) if errno == EAGAIN || errno == EINTR) => {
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
    cb = (*cs)
        .all_blocks
        .tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb)
            .all_entry
            .tqe_next;
        1 as ::core::ffi::c_int != 0
    } {
        if (*cb).size != 0 as size_t {
            break;
        }
        // Reached only while `size` is zero, which marks a reply block; those
        // always carry a line.
        let line: &Vec<u8> = (*cb)
            .line
            .as_deref()
            .expect("reply block without a line");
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
        write!(&mut message, "%extended-output %{pane} {age} : ").expect("writing to a byte vector cannot fail");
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
            (*wp)
                .id
                .get(),
            age,
            (*c).flags as ::core::ffi::c_ulonglong & CLIENT_CONTROL_PAUSEAFTER != 0,
        )
    });
    new_data = window_pane_get_new_data(wp, &raw mut (*cp).offset, &raw mut new_size) as *mut u_char;
    if new_size < size {
        fatalx(b"not enough data: %zu < %zu\0".as_ptr() as *const ::core::ffi::c_char, new_size, size);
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
        cb = (*cp)
            .blocks
            .tqh_first;
        while !cb.is_null() && {
            cb1 = (*cb)
                .entry
                .tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            if !(*cb)
                .entry
                .tqe_next
                .is_null()
            {
                (*(*cb)
                    .entry
                    .tqe_next)
                    .entry
                    .tqe_prev = (*cb)
                    .entry
                    .tqe_prev;
            } else {
                (*cp)
                    .blocks
                    .tqh_last = (*cb)
                    .entry
                    .tqe_prev;
            }
            *(*cb)
                .entry
                .tqe_prev = (*cb)
                .entry
                .tqe_next;
            control_free_block(cs, cb);
            cb = cb1;
        }
        control_flush_all_blocks(c);
        return 0 as ::core::ffi::c_int;
    }
    while used != limit
        && !(*cp)
            .blocks
            .tqh_first
            .is_null()
    {
        if control_check_age(c, wp, cp) != 0 {
            message = None;
            break;
        } else {
            cb = (*cp)
                .blocks
                .tqh_first;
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
            (*cb).size = (*cb)
                .size
                .wrapping_sub(size);
            if (*cb).size == 0 as size_t {
                if !(*cb)
                    .entry
                    .tqe_next
                    .is_null()
                {
                    (*(*cb)
                        .entry
                        .tqe_next)
                        .entry
                        .tqe_prev = (*cb)
                        .entry
                        .tqe_prev;
                } else {
                    (*cp)
                        .blocks
                        .tqh_last = (*cb)
                        .entry
                        .tqe_prev;
                }
                *(*cb)
                    .entry
                    .tqe_prev = (*cb)
                    .entry
                    .tqe_next;
                control_free_block(cs, cb);
                cb = (*cs)
                    .all_blocks
                    .tqh_first;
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
    return !(*cp)
        .blocks
        .tqh_first
        .is_null() as ::core::ffi::c_int;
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
        cp = (*cs)
            .pending_list
            .tqh_first;
        while !cp.is_null() && {
            cp1 = (*cp)
                .pending_entry
                .tqe_next;
            1 as ::core::ffi::c_int != 0
        } {
            if control_write_queue(cs) >= CONTROL_BUFFER_HIGH as size_t {
                break;
            }
            if control_write_pending(c, cp, limit) == 0 {
                if !(*cp)
                    .pending_entry
                    .tqe_next
                    .is_null()
                {
                    (*(*cp)
                        .pending_entry
                        .tqe_next)
                        .pending_entry
                        .tqe_prev = (*cp)
                        .pending_entry
                        .tqe_prev;
                } else {
                    (*cs)
                        .pending_list
                        .tqh_last = (*cp)
                        .pending_entry
                        .tqe_prev;
                }
                *(*cp)
                    .pending_entry
                    .tqe_prev = (*cp)
                    .pending_entry
                    .tqe_next;
                (*cp).pending_flag = 0 as ::core::ffi::c_int;
                (*cs).pending_count = (*cs)
                    .pending_count
                    .wrapping_sub(1);
            }
            cp = cp1;
        }
    }
}
unsafe fn control_sub_change(mut change: *mut monitor_change, _data: *mut ::core::ffi::c_void) {
    let mut c: *mut client = (*change).c;
    let mut s: *mut session = (*change).s;
    let mut wl: *mut winlink = (*change).wl;
    let mut wp: *mut window_pane = (*change).wp;
    control_notify_fmt(c, |line| {
        line.bytes(b"%subscription-changed ");
        line.c_str((*change).name);
        write!(
            line,
            " ${} ",
            (*s).id
                .get()
        );
        // The target is reported as far as it is known; the unknown parts of a
        // window/pane triple are held open with "-".
        if !wp.is_null() {
            let w: *mut window = (*wp).window as *mut window;
            write!(
                line,
                "@{} {} %{}",
                (*w).id
                    .get(),
                (*wl).idx,
                (*wp)
                    .id
                    .get()
            );
        } else if !wl.is_null() {
            let w: *mut window = (*wl).window;
            write!(
                line,
                "@{} {} -",
                (*w).id
                    .get(),
                (*wl).idx
            );
        } else {
            line.bytes(b"- - -");
        }
        line.bytes(b" : ");
        line.c_str((*change).value);
    });
}
/// The role that owns this control client's monitor set.
///
/// Only reached once a monitor exists, so the handle the client was created
/// with is always there by then.
unsafe fn control_core(c: *mut client) -> CoreHandle {
    (*c).core_handle
        .expect("control client missing core handle")
}

/// Builds one empty control state, owned by the `Box` that produced it and
/// released by [`control_finalize`].
///
/// The two TAILQ heads point back into the allocation, so they can only be
/// linked once the state has its final address. The pane and window registries
/// start empty and own what they are given; everything else starts at the value
/// upstream's `xcalloc` left behind.
unsafe fn control_state_new() -> *mut control_state {
    let deferred = OpaqueBox::try_new(DeferredLines::new())
        .unwrap_or_else(|_| control_out_of_memory(size_of::<DeferredLines>()));
    let panes = OpaqueBox::try_new(ControlPanes::new())
        .unwrap_or_else(|_| control_out_of_memory(size_of::<ControlPanes>()));
    let windows = OpaqueBox::try_new(ControlWindows::new())
        .unwrap_or_else(|_| control_out_of_memory(size_of::<ControlWindows>()));
    let cs = Box::into_raw(control_alloc(control_state {
        panes,
        windows,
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
        subs: None,
        guard_depth: 0,
        deferred,
    }));
    (*cs)
        .pending_list
        .tqh_last = &raw mut (*cs)
        .pending_list
        .tqh_first;
    (*cs)
        .all_blocks
        .tqh_last = &raw mut (*cs)
        .all_blocks
        .tqh_first;
    cs
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_start(mut c: *mut client) {
    let mut cs: *mut control_state = ::core::ptr::null_mut::<control_state>();
    let controlcontrol = (*c).flags & CLIENT_CONTROLCONTROL as uint64_t != 0;
    let identified = client_identified(c);
    let stdin = identified
        .stdin
        .take();
    let mut stdout = identified
        .stdout
        .take();
    if controlcontrol {
        // -CC multiplexes both directions over stdin, so stdout is closed
        // rather than becoming a write target.
        stdout = None;
    }
    cs = control_state_new();
    (*c).control_state = cs;
    (*cs).subs = Some(monitor_create_client(c, Some(control_sub_change), NULL));
    let key = (*c)
        .model_key
        .expect("control client missing model key");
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
    let read = (*cs)
        .read_endpoint
        .get();
    if !read.is_null() {
        (*read).set_read_enabled(true);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_discard(mut c: *mut client) {
    let mut cs: *mut control_state = (*c).control_state;
    // The panes stay registered; only the output they have queued goes.
    let mut index: usize = 0;
    while let Some(cp) = control_pane_at(cs, index) {
        control_discard_pane(c, cp);
        index += 1;
    }
    let read = (*cs)
        .read_endpoint
        .get();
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
    cb = (*cs)
        .all_blocks
        .tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb)
            .all_entry
            .tqe_next;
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
            CONTROL_LIFECYCLE_CLOSE_REQUESTED | CONTROL_LIFECYCLE_CLOSING | CONTROL_LIFECYCLE_CLOSE_UNOPENED
        )
    {
        return;
    }
    if let Some(key) = (*cs)
        .subs
        .take()
    {
        monitor_destroy(control_core(c), key);
    }
    (*cs).encode_requested = 0;
    let read = (*cs)
        .read_endpoint
        .get();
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
    if cs.is_null() {
        return;
    }
    let immediate = (*cs)
        .write_immediate
        .cast::<ImmediateControlOutput>();
    if let Some(key) = (*cs)
        .subs
        .take()
    {
        monitor_destroy(control_core(c), key);
    }
    (*cs).read_endpoint = EndpointHandle::NULL;
    (*cs).write_endpoint = EndpointHandle::NULL;
    control_reset_offsets(c);
    drop(
        (*cs)
            .windows
            .take_all(),
    );
    cb = (*cs)
        .all_blocks
        .tqh_first;
    while !cb.is_null() && {
        cb1 = (*cb)
            .all_entry
            .tqe_next;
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

#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_add_sub(
    mut c: *mut client,
    mut name: *const ::core::ffi::c_char,
    mut r#type: monitor_type,
    mut id: ::core::ffi::c_int,
    mut format: *const ::core::ffi::c_char,
) {
    let mut cs: *mut control_state = (*c).control_state;
    if let Some(key) = (*cs).subs {
        monitor_add(control_core(c), key, name, r#type, id, format, MONITOR_NOTIFY_INITIAL);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn control_remove_sub(mut c: *mut client, mut name: *const ::core::ffi::c_char) {
    let mut cs: *mut control_state = (*c).control_state;
    if let Some(key) = (*cs).subs {
        monitor_remove(control_core(c), key, name);
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::{
        CONTROL_BUFFER_LOW, EndpointHandle, control_append_block, control_create_write_target,
        control_encode_at_low_watermark, control_write_queue, size_t,
    };
    use crate::runtime::io::ModelLink;
    use allocation::control_client;
    use line::OwnedControlState;

    /// Ask for an encode with the write queue already holding `queued` bytes
    /// and one notification line stored behind pane output. Returns whether
    /// the line was still stored afterwards and the queue length.
    fn encode_with_queued(queued: usize) -> (bool, usize) {
        let (stream, _peer) = UnixStream::pair().expect("failed to create control output");
        let (endpoint, immediate) = unsafe { control_create_write_target(stream.into(), ModelLink::Role) };
        assert!(immediate.is_null(), "a socket must use the pollable endpoint");
        let state = OwnedControlState::new();
        unsafe {
            (*state.0).write_endpoint = endpoint;
            (*endpoint.get()).write(&vec![b'o'; queued]);
            control_append_block(state.0, 0 as size_t, Some(b"%pause %7".to_vec()));

            control_encode_at_low_watermark(control_client(state.0));

            let result = (
                !(*state.0)
                    .all_blocks
                    .tqh_first
                    .is_null(),
                control_write_queue(state.0),
            );
            (*state.0).write_endpoint = EndpointHandle::NULL;
            drop(Box::from_raw(endpoint.get()));
            result
        }
    }

    #[test]
    fn a_stored_line_waits_while_the_write_queue_is_above_the_low_watermark() {
        // Upstream's write callback does not run until libevent has drained
        // the buffer to CONTROL_BUFFER_LOW, so nothing is added behind these.
        let queued = CONTROL_BUFFER_LOW as usize + 1;
        assert_eq!(encode_with_queued(queued), (true, queued));
    }

    #[test]
    fn a_stored_line_is_flushed_once_the_write_queue_is_at_the_low_watermark() {
        let queued = CONTROL_BUFFER_LOW as usize;
        assert_eq!(encode_with_queued(queued), (false, queued + b"%pause %7\n".len()));
    }

    mod bytes {
        use super::super::{append_control_output_bytes, control_wait_exit_line, new_control_output_message};
        use crate::runtime::buffer::Buffer;

        #[test]
        fn output_encoding_preserves_binary_bytes_and_octal_escaping() {
            let mut message = new_control_output_message(7, 0, false);
            append_control_output_bytes(&mut message, b"A\0\n\\\x1f \x7f\xff");

            assert_eq!(message, b"%output %7 A\\000\\012\\134\\037 \x7f\xff");
        }

        #[test]
        fn extended_output_accumulates_chunks_under_one_header() {
            let mut message = new_control_output_message(42, 1234, true);
            append_control_output_bytes(&mut message, b"first");
            append_control_output_bytes(&mut message, b"\nsecond");

            assert_eq!(message, b"%extended-output %42 1234 : first\\012second");
        }

        #[test]
        fn wait_exit_lines_preserve_split_non_utf8_and_stop_on_empty_line() {
            let mut buffer = Buffer::new();
            buffer
                .append(b"\xffsplit")
                .unwrap();
            assert!(!control_wait_exit_line(&mut buffer).unwrap());
            assert_eq!(buffer.as_bytes(), b"\xffsplit");

            buffer
                .append(b"\nnext\n")
                .unwrap();
            assert!(!control_wait_exit_line(&mut buffer).unwrap());
            assert_eq!(buffer.len(), 0);

            buffer
                .append(b"\nremaining")
                .unwrap();
            assert!(control_wait_exit_line(&mut buffer).unwrap());
            assert_eq!(buffer.as_bytes(), b"remaining");
        }
    }

    mod immediate_output {
        use std::fs::OpenOptions;
        use std::os::fd::OwnedFd;
        use std::os::unix::net::UnixStream;

        use super::super::{ImmediateControlOutput, control_create_write_target};
        use crate::runtime::io::ModelLink;
        use crate::runtime::witness::live_counts;

        #[test]
        fn immediate_outputs_do_not_enter_the_pollable_endpoint_path() {
            let null: OwnedFd = OpenOptions::new()
                .write(true)
                .open("/dev/null")
                .expect("failed to open /dev/null")
                .into();
            let baseline = live_counts().descriptors;
            let (endpoint, immediate) = unsafe { control_create_write_target(null, ModelLink::Role) };
            assert!(endpoint.is_null());
            assert!(!immediate.is_null());
            // No endpoint and no resource root holds this descriptor, so the immediate
            // output is the only thing that can report it.
            assert_eq!(live_counts().descriptors, baseline + 1);
            unsafe {
                drop(Box::<ImmediateControlOutput>::from_raw(immediate.cast()));
            }
            assert_eq!(live_counts().descriptors, baseline);

            let (stream, _peer) = UnixStream::pair().expect("failed to create pollable control output");
            let (endpoint, immediate) = unsafe { control_create_write_target(stream.into(), ModelLink::Role) };
            assert!(!endpoint.is_null());
            assert!(immediate.is_null());
            unsafe {
                drop(Box::from_raw(endpoint.get()));
            }
        }
    }

    mod subscription {
        //! What a control client's teardown does with the monitor set it owns.
        //!
        //! The set is named by a key rather than held by pointer, so nothing about the
        //! key itself says whether the set behind it is still there. The only thing
        //! keeping `control_stop` and `control_finalize` from destroying it twice is
        //! that whichever runs first takes the key out of the state.

        use std::mem::MaybeUninit;

        use crate::app::core::CoreState;
        use crate::events::monitor::monitor_create_client;
        use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

        use super::super::*;

        /// A `client` the teardown paths can read without constructing the rest of
        /// one. Dropping the MaybeUninit box releases storage without dropping the
        /// partially initialized client.
        fn subscribing_client(core: &CoreState, cs: *mut control_state) -> Box<MaybeUninit<client>> {
            let mut storage = Box::new(MaybeUninit::<client>::uninit());
            let c = storage
                .as_mut_ptr()
                .cast::<client>();
            unsafe {
                std::ptr::write(
                    &raw mut (*c).name,
                    b"control-subs\0"
                        .as_ptr()
                        .cast::<core::ffi::c_char>(),
                );
                std::ptr::write(&raw mut (*c).control_state, cs);
                std::ptr::write(&raw mut (*c).core_handle, Some(core.handle()));
                // `control_start` stores the key it gets back here; everything it does
                // around that is about descriptors, which no teardown path consults.
                (*cs).subs = Some(monitor_create_client(c, Some(control_sub_change), NULL));
            }
            storage
        }

        #[test]
        fn control_stop_destroys_the_subscription_set_and_leaves_finalize_nothing() {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("control subscription runtime");
            let core = Box::new(CoreState::new());
            let cs = unsafe { control_state_new() };
            let mut storage = subscribing_client(&core, cs);
            let c = storage.as_mut_ptr();
            let key = unsafe { (*cs).subs }.expect("the client was given a subscription set");
            let armed = || unsafe {
                core.handle()
                    .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
            };

            {
                let _entered = runtime.enter();
                unsafe {
                    control_add_sub(
                        c,
                        c"@live".as_ptr(),
                        monitor_type::MONITOR_SESSION,
                        -1,
                        c"#{session_name}".as_ptr(),
                    );
                }
            }
            assert!(armed(), "a subscribed set arms its own check");

            unsafe { control_stop(c) };

            assert!(
                unsafe { (*cs).subs }.is_none(),
                "the key goes with the set, so a later teardown has nothing to destroy",
            );
            assert!(!armed(), "the set was really destroyed, not just forgotten by the state",);
            assert_eq!(unsafe { (*cs).lifecycle }, CONTROL_LIFECYCLE_CLOSE_UNOPENED);

            unsafe { drop(Box::from_raw(cs)) };
        }
    }

    mod line {
        use super::super::{
            DeferredLines, OpaqueBox, control_append_block, control_block, control_build_line,
            control_free_block, control_guard_line, control_log_precision, control_owned_payload,
            control_reply_charge, control_state, control_state_new, control_take_block_line, size_t,
        };
        use std::mem::size_of;

        #[test]
        fn guard_lines_spell_the_command_identity_the_way_the_protocol_does() {
            assert_eq!(control_guard_line(b"begin", 1_700_000_000, 3, 1), b"%begin 1700000000 3 1");
            assert_eq!(control_guard_line(b"end", 0, 0, 0), b"%end 0 0 0");
            // The time is signed and the number unsigned, as the guard's own arguments
            // are; neither is reformatted on the way out.
            assert_eq!(control_guard_line(b"error", -1, 4_294_967_295, -2), b"%error -1 4294967295 -2");
        }

        #[test]
        fn lines_keep_raw_bytes_that_are_not_utf8() {
            let line = control_build_line(|line| {
                line.bytes(b"%output %1 ");
                line.bytes(b"\xff\xfe\x80");
            });

            assert_eq!(line, b"%output %1 \xff\xfe\x80");
        }

        #[test]
        fn a_line_ends_at_its_first_nul_and_never_arrives_half_built() {
            let line = control_build_line(|line| {
                line.bytes(b"kept");
                line.bytes(b"\0dropped");
                line.bytes(b" also dropped");
            });

            assert_eq!(line, b"kept");
            // Only the surviving bytes are charged against the reply budget, plus the
            // terminator upstream measured.
            assert_eq!(control_reply_charge(&line), 5);
        }

        #[test]
        fn an_empty_line_still_costs_its_terminator() {
            let line = control_build_line(|line| line.bytes(b"\0"));

            assert!(line.is_empty());
            assert_eq!(control_reply_charge(&line), 1);
        }

        /// A `control_state` built and released exactly the way `control_start` and
        /// `control_finalize` do it: one owning allocation that takes its queue, its
        /// blocks and their lines down with it.
        pub(super) struct OwnedControlState(pub(super) *mut control_state);

        impl OwnedControlState {
            pub(super) fn new() -> Self {
                Self(unsafe { control_state_new() })
            }

            /// Queues one reply block the way `control_write_line` does, charge included.
            unsafe fn push_reply(&self, line: Vec<u8>) -> *mut control_block {
                let cs = self.0;
                let charge = control_reply_charge(&line);
                let cb = control_append_block(cs, 0 as size_t, Some(line));
                (*cs).queued_reply_bytes = (*cs)
                    .queued_reply_bytes
                    .wrapping_add(charge);
                cb
            }
        }

        impl Drop for OwnedControlState {
            fn drop(&mut self) {
                unsafe {
                    let mut cb = (*self.0)
                        .all_blocks
                        .tqh_first;
                    while !cb.is_null() {
                        let next = (*cb)
                            .all_entry
                            .tqe_next;
                        control_free_block(self.0, cb);
                        cb = next;
                    }
                    drop(Box::from_raw(self.0));
                }
            }
        }

        #[test]
        fn a_native_line_handle_stays_one_pointer_wide_inside_the_declared_struct() {
            // The state and its blocks are still reached by pointer from generated
            // `extern` declarations, so an owning handle must not change the field's
            // width or the struct's layout.
            assert_eq!(size_of::<Option<OpaqueBox<Vec<u8>>>>(), size_of::<*mut core::ffi::c_void>());
            assert_eq!(size_of::<OpaqueBox<DeferredLines>>(), size_of::<*mut core::ffi::c_void>());
        }

        #[test]
        fn an_output_block_carries_no_line() {
            let state = OwnedControlState::new();
            unsafe {
                let cb = control_append_block(state.0, 12 as size_t, None);
                assert_eq!((*cb).size, 12);
                assert!(
                    (*cb)
                        .line
                        .is_none()
                );
                assert!(control_take_block_line(cb).is_none());
            }
        }

        #[test]
        fn a_block_gives_up_its_line_once_and_keeps_the_bytes_intact() {
            let state = OwnedControlState::new();
            unsafe {
                let cb = state.push_reply(b"%begin 1 2 3".to_vec());

                let taken = control_take_block_line(cb).expect("block was queued with a line");
                assert_eq!(taken, b"%begin 1 2 3");
                // The block no longer owns it, so a second release cannot double free.
                assert!(control_take_block_line(cb).is_none());

                control_free_block(state.0, cb);
            }
        }

        #[test]
        fn freeing_a_block_that_still_holds_its_line_refunds_the_charge() {
            let state = OwnedControlState::new();
            unsafe {
                let cb = state.push_reply(b"%output %1 hi".to_vec());
                assert_eq!((*state.0).queued_reply_bytes, control_reply_charge(b"%output %1 hi"));

                // Releases the line it still owns and gives the budget back.
                control_free_block(state.0, cb);

                assert_eq!((*state.0).queued_reply_bytes, 0);
                assert!(
                    (*state.0)
                        .all_blocks
                        .tqh_first
                        .is_null()
                );
            }
        }

        #[test]
        fn deferred_notifications_are_released_with_the_state_that_owns_them() {
            let state = OwnedControlState::new();
            unsafe {
                (*state.0)
                    .deferred
                    .push_back(b"%window-add @1".to_vec());
                (*state.0)
                    .deferred
                    .push_back(b"%unlinked-window-add @2".to_vec());

                // What `control_flush_deferred` takes: the batch in production order,
                // leaving the queue usable for whatever the flush itself writes.
                let flushed: Vec<Vec<u8>> = core::mem::take(&mut *(*state.0).deferred)
                    .into_iter()
                    .collect();

                assert_eq!(flushed, vec![b"%window-add @1".to_vec(), b"%unlinked-window-add @2".to_vec()]);
                assert!(
                    (*state.0)
                        .deferred
                        .is_empty()
                );
            }
            // Dropping the state releases the queue with it; under Miri or a leak
            // checker this is the half a raw `free()` on its own would have skipped.
            drop(state);
        }

        #[test]
        fn every_line_a_control_client_still_holds_is_counted_once_with_its_storage() {
            let state = OwnedControlState::new();
            unsafe {
                assert_eq!(control_owned_payload(state.0), (0, 0));

                let deferred = b"%window-add @1".to_vec();
                let queued = b"%begin 1 2 3".to_vec();
                let expected = (deferred.len() + queued.len(), deferred.capacity() + queued.capacity());
                (*state.0)
                    .deferred
                    .push_back(deferred);
                state.push_reply(queued);

                assert_eq!(control_owned_payload(state.0), expected);
            }
        }

        #[test]
        fn a_deferred_line_handed_to_a_block_is_not_counted_on_both_sides() {
            let state = OwnedControlState::new();
            unsafe {
                (*state.0)
                    .deferred
                    .push_back(b"%window-add @1".to_vec());
                let held = control_owned_payload(state.0);

                // What the guard block's flush does with each line it releases.
                let line = (*state.0)
                    .deferred
                    .pop_front()
                    .expect("line was deferred");
                state.push_reply(line);

                assert_eq!(control_owned_payload(state.0), held);
            }
        }

        #[test]
        fn an_output_block_leaves_its_bytes_to_the_pane_that_still_holds_them() {
            let state = OwnedControlState::new();
            unsafe {
                control_append_block(state.0, 4096 as size_t, None);

                assert_eq!(control_owned_payload(state.0), (0, 0));
            }
        }

        #[test]
        fn flushing_and_finalising_release_every_line_the_client_held() {
            let state = OwnedControlState::new();
            unsafe {
                (*state.0)
                    .deferred
                    .push_back(b"%window-add @1".to_vec());
                let cb = state.push_reply(b"%begin 1 2 3".to_vec());

                // A flushed block gives its line and its budget back.
                control_free_block(state.0, cb);
                assert_eq!((*state.0).queued_reply_bytes, 0);

                // What finalize is left with, and takes down with the state.
                assert_eq!(control_owned_payload(state.0), (14, 14));
            }
        }

        #[test]
        fn a_logged_line_never_asks_printf_for_a_negative_precision() {
            // `%.*s` reads a negative precision as "no precision" and would then run
            // past a buffer that carries no terminator.
            assert_eq!(control_log_precision(0), 0);
            assert_eq!(control_log_precision(14), 14);
            // A length no `int` can hold truncates instead of wrapping negative.
            assert_eq!(control_log_precision(usize::MAX), core::ffi::c_int::MAX);
        }
    }

    pub(super) mod allocation {
        //! Exit behaviour of control line ownership when a heap reservation is refused.
        //!
        //! Control objects used to come from `xcalloc`, which logged the size it could
        //! not get and left with status 1. The native holders now take the fallible
        //! `Box`/`VecDeque`/`Vec` form -- including the registries that own the panes
        //! and windows -- and end in [`super::super::control_out_of_memory`] instead of
        //! aborting. That is a process-level fact, so every case re-runs this test
        //! binary as a child under a `malloc` interposer that refuses exactly the one
        //! reservation under test, after setup has already succeeded.
        //!
        //! [`VecDeque::try_reserve`]`(usize::MAX)` can synthesise a [`TryReserveError`]
        //! without asking the allocator. That helper is not the proof: the child tests
        //! refuse a real reservation on the production path.

        use std::collections::VecDeque;
        use std::mem::{ManuallyDrop, MaybeUninit, size_of};
        use std::path::{Path, PathBuf};
        use std::process::{Command, Output};

        use crate::app::log::{log_add_level, log_open};
        use crate::app::server_client::client;
        use crate::mux::PaneId;
        use crate::platform::libc_bindings::setenv;

        use super::super::{
            DeferredLines, control_add_pane, control_append_block, control_block, control_get_window_size,
            control_notify_fmt, control_pane, control_set_window_size, control_state, control_state_new,
            control_window, size_t, u_int, window_pane, window_pane_offset,
        };

        const CHILD_ENV: &str = "SOMA_CONTROL_ALLOC_FAILURE_CHILD";
        const SITE_ENV: &str = "SOMA_CONTROL_ALLOC_SITE";
        const FAIL_SIZE_ENV: &str = "SOMA_CONTROL_ALLOC_FAIL_SIZE";
        const CHILD_TEST: &str = "control::tests::allocation::allocation_failure_child";
        const MARKER: &str = "control-allocation-marker";
        const PROCEEDED: &str = "proceeded";

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Site {
            DeferredHolder,
            State,
            LineHolder,
            Block,
            Reserve,
            Pane,
            PaneRegistry,
            WindowRegistry,
        }

        /// Every case, in the order the negative control exercises them.
        const SITES: [Site; 8] = [
            Site::DeferredHolder,
            Site::State,
            Site::LineHolder,
            Site::Block,
            Site::Reserve,
            Site::Pane,
            Site::PaneRegistry,
            Site::WindowRegistry,
        ];

        impl Site {
            fn name(self) -> &'static str {
                match self {
                    Self::DeferredHolder => "deferred-holder",
                    Self::State => "state",
                    Self::LineHolder => "line-holder",
                    Self::Block => "block",
                    Self::Reserve => "reserve",
                    Self::Pane => "pane",
                    Self::PaneRegistry => "pane-registry",
                    Self::WindowRegistry => "window-registry",
                }
            }

            fn parse(name: &str) -> Option<Self> {
                SITES
                    .into_iter()
                    .find(|site| site.name() == name)
            }

            /// Byte count the interposer refuses. This is the real reservation, not the
            /// diagnostic size [`super::super::control_out_of_memory`] reports for a grow.
            fn fail_size(self) -> usize {
                match self {
                    Self::DeferredHolder => size_of::<DeferredLines>(),
                    Self::State => size_of::<control_state>(),
                    Self::LineHolder => size_of::<Vec<u8>>(),
                    Self::Block => size_of::<control_block>(),
                    Self::Reserve => deferred_reserve_malloc_size(),
                    Self::Pane => size_of::<control_pane>(),
                    Self::PaneRegistry => registry_reserve_malloc_size::<Box<control_pane>>(),
                    Self::WindowRegistry => registry_reserve_malloc_size::<control_window>(),
                }
            }

            /// Size the fatal text quotes. A queue or registry grow reports the
            /// element, matching the production call, not the buffer the allocator
            /// actually saw.
            fn diagnostic_bytes(self) -> usize {
                match self {
                    Self::DeferredHolder => size_of::<DeferredLines>(),
                    Self::State => size_of::<control_state>(),
                    Self::LineHolder | Self::Reserve => size_of::<Vec<u8>>(),
                    Self::Block => size_of::<control_block>(),
                    Self::Pane => size_of::<control_pane>(),
                    Self::PaneRegistry => size_of::<Box<control_pane>>(),
                    Self::WindowRegistry => size_of::<control_window>(),
                }
            }
        }

        /// Overflowing `try_reserve` never reaches malloc. The child tests below are
        /// what prove the production allocation path.
        #[test]
        fn a_forced_try_reserve_error_is_not_the_allocation_path() {
            let mut deferred = DeferredLines::new();
            assert!(
                deferred
                    .try_reserve(usize::MAX)
                    .is_err(),
                "capacity overflow should fail without asking the allocator"
            );
            assert!(deferred.is_empty(), "a synthesised reserve error must not queue a line");
        }

        #[test]
        fn deferred_holder_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::DeferredHolder);
        }

        #[test]
        fn state_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::State);
        }

        #[test]
        fn queued_line_holder_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::LineHolder);
        }

        #[test]
        fn block_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Block);
        }

        #[test]
        fn deferred_queue_reserve_failure_exits_like_fatal() {
            prove_fatal(Site::Reserve);
        }

        #[test]
        fn pane_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Pane);
        }

        #[test]
        fn pane_registry_growth_failure_exits_like_fatal() {
            prove_fatal(Site::PaneRegistry);
        }

        #[test]
        fn window_registry_growth_failure_exits_like_fatal() {
            prove_fatal(Site::WindowRegistry);
        }

        /// Negative control: the same children and the same payloads with only the
        /// interposer removed. Each path then finishes and writes `proceeded`, so the
        /// fatal exits above are attributable to the injected failure rather than to
        /// the payload or the child harness.
        #[test]
        fn control_allocation_paths_proceed_without_the_injected_failure() {
            for site in SITES {
                let run_root = new_run_root(&format!("control-{}", site.name()));
                let output = run_child(&run_root, site, None);
                let log = child_log(&run_root);

                assert_eq!(
                    output
                        .status
                        .code(),
                    Some(0),
                    "{} control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                    site.name(),
                    output.status,
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr),
                );
                assert!(
                    !log.contains("fatal:"),
                    "{} control child reported a fatal without an injected failure:\n{log}",
                    site.name(),
                );
                assert!(
                    run_root
                        .join(PROCEEDED)
                        .is_file(),
                    "{} control child never reached the end of the production path",
                    site.name(),
                );

                std::fs::remove_dir_all(&run_root)
                    .expect("failed to clean control allocation control directory");
            }
        }

        fn prove_fatal(site: Site) {
            let run_root = new_run_root(site.name());
            let preload = compile_interposer(&run_root);

            let output = run_child(&run_root, site, Some(&preload));
            let log = child_log(&run_root);

            assert_fatal_exit(&output, &log, site);
            assert_timestamped_fatal(
                &log,
                &format!("fatal: Cannot allocate memory: xcalloc: allocating {} bytes", site.diagnostic_bytes()),
            );
            assert_nothing_reached_a_sink(&output, &log, site);
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{} wrote proceeded after a refused allocation",
                site.name(),
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean control allocation failure directory");
        }

        fn assert_fatal_exit(output: &Output, log: &str, site: Site) {
            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                site.name(),
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{} aborted in the allocator instead of exiting like fatal:\n{stderr}",
                site.name(),
            );
        }

        fn assert_timestamped_fatal(log: &str, expected: &str) {
            let line = log
                .lines()
                .find(|line| line.ends_with(expected))
                .unwrap_or_else(|| panic!("no {expected:?} line in child log:\n{log}"));
            let (timestamp, text) = line
                .split_once(' ')
                .unwrap_or_else(|| panic!("fatal line has no timestamp: {line:?}"));
            let (seconds, microseconds) = timestamp
                .split_once('.')
                .unwrap_or_else(|| panic!("fatal timestamp is not seconds.microseconds: {line:?}"));
            assert!(
                !seconds.is_empty()
                    && seconds
                        .bytes()
                        .all(|byte| byte.is_ascii_digit()),
                "fatal timestamp has no seconds: {line:?}",
            );
            assert!(
                microseconds.len() == 6
                    && microseconds
                        .bytes()
                        .all(|byte| byte.is_ascii_digit()),
                "fatal timestamp has no six-digit microseconds: {line:?}",
            );
            assert_eq!(text, expected, "unexpected fatal text");
        }

        fn assert_nothing_reached_a_sink(output: &Output, log: &str, site: Site) {
            assert!(
                !log.contains("writing line:") && !log.contains("storing line:"),
                "{} leaked a line toward the sink:\n{log}",
                site.name(),
            );
            for (stream, bytes) in [("stdout", &output.stdout), ("stderr", &output.stderr)] {
                assert!(
                    !String::from_utf8_lossy(bytes).contains(MARKER),
                    "{} leaked a line to {stream}:\n{}",
                    site.name(),
                    String::from_utf8_lossy(bytes),
                );
            }
        }

        fn new_run_root(case: &str) -> PathBuf {
            let run_root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("_ref/tmp")
                .join(format!("control-allocation-failure-{case}-{}", std::process::id()));
            std::fs::create_dir_all(&run_root).expect("failed to create control allocation test directory");
            run_root
        }

        fn compile_interposer(run_root: &Path) -> PathBuf {
            let preload = run_root.join("control-allocation-failure.so");
            let compile = Command::new("/usr/bin/timeout")
                .args(["--kill-after=1s", "10s", "cc", "-shared", "-fPIC", "-Werror"])
                .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/control_allocation_failure.c"))
                .arg("-o")
                .arg(&preload)
                .output()
                .expect("failed to launch cc for the control allocation interposer");
            assert!(
                compile
                    .status
                    .success(),
                "failed to compile the control allocation interposer:\n{}",
                String::from_utf8_lossy(&compile.stderr),
            );
            preload
        }

        fn run_child(run_root: &Path, site: Site, preload: Option<&Path>) -> Output {
            let executable = std::env::current_exe().expect("missing current unit-test executable");
            let mut child = Command::new("/usr/bin/timeout");
            child
                .args(["--signal=TERM", "--kill-after=1s", "5s"])
                .arg(executable)
                .args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
                .env(CHILD_ENV, "1")
                .env(SITE_ENV, site.name())
                .env(
                    FAIL_SIZE_ENV,
                    site.fail_size()
                        .to_string(),
                )
                .env("LC_ALL", "C")
                .current_dir(run_root);
            if let Some(preload) = preload {
                child.env("LD_PRELOAD", preload);
            }
            child
                .output()
                .expect("failed to launch control allocation child")
        }

        fn child_log(run_root: &Path) -> String {
            std::fs::read_dir(run_root)
                .expect("failed to inspect control allocation test directory")
                .map(|entry| {
                    entry
                        .expect("failed to inspect control allocation artifact")
                        .path()
                })
                .find(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("tmux-control-allocation-"))
                })
                .map(|path| std::fs::read_to_string(path).expect("failed to read control allocation log"))
                .unwrap_or_default()
        }

        fn open_child_log() {
            unsafe {
                log_add_level();
                log_open(c"control-allocation".as_ptr());
            }
        }

        fn current_site() -> Option<Site> {
            std::env::var(SITE_ENV)
                .ok()
                .as_deref()
                .and_then(Site::parse)
        }

        /// Arms the interposer without a Rust heap allocation that could match the
        /// refused size. `FAIL_SIZE` is already in the environment from the parent.
        fn arm_interposer() {
            unsafe {
                setenv(
                    b"SOMA_CONTROL_ALLOC_ARMED\0"
                        .as_ptr()
                        .cast(),
                    b"1\0"
                        .as_ptr()
                        .cast(),
                    1,
                );
            }
        }

        /// Called from the production notify path after the line exists and has been
        /// logged, so a reserve failure cannot be mistaken for the line buffer or the
        /// log formatter running out of memory.
        pub(in crate::control) fn arm_deferred_reserve_fault() {
            if current_site() != Some(Site::Reserve) {
                return;
            }
            arm_interposer();
        }

        fn deferred_reserve_malloc_size() -> usize {
            let mut probe = VecDeque::<Vec<u8>>::new();
            probe
                .try_reserve(1)
                .expect("probe reserve for the empty deferred queue");
            probe
                .capacity()
                .checked_mul(size_of::<Vec<u8>>())
                .expect("deferred reserve size overflow")
        }

        /// Bytes the allocator sees when an empty registry takes its first entry. The
        /// registries grow a vector, so the reservation is a whole capacity, not the
        /// element the production call reports.
        fn registry_reserve_malloc_size<T>() -> usize {
            let mut probe = Vec::<T>::new();
            probe
                .try_reserve(1)
                .expect("probe reserve for an empty registry");
            probe
                .capacity()
                .checked_mul(size_of::<T>())
                .expect("registry reserve size overflow")
        }

        fn mark_proceeded() {
            std::fs::write(PROCEEDED, b"1").expect("failed to record control allocation progress");
        }

        /// A `client` the paths under test can read without constructing the rest of
        /// one. Only `name` and `control_state` are written; the box is leaked so Drop
        /// never runs on the uninitialised remainder.
        pub(super) fn control_client(cs: *mut control_state) -> *mut client {
            let mut storage = Box::new(MaybeUninit::<client>::uninit());
            let c = storage
                .as_mut_ptr()
                .cast::<client>();
            unsafe {
                std::ptr::write(
                    &raw mut (*c).name,
                    b"control-alloc\0"
                        .as_ptr()
                        .cast::<core::ffi::c_char>(),
                );
                std::ptr::write(&raw mut (*c).control_state, cs);
            }
            let _ = ManuallyDrop::new(storage);
            c
        }

        /// The same client with a guard block open, which is what makes the notify
        /// path defer its line instead of writing it.
        fn notify_client(cs: *mut control_state) -> *mut client {
            let c = control_client(cs);
            unsafe { (*cs).guard_depth = 1 };
            c
        }

        /// A `window_pane` the pane registration path can read without constructing the
        /// rest of one. Only `id` and `offset` are written; the box is leaked for the
        /// same reason [`control_client`]'s is.
        fn registration_pane(id: u_int) -> *mut window_pane {
            let mut storage = Box::new(MaybeUninit::<window_pane>::uninit());
            let wp = storage
                .as_mut_ptr()
                .cast::<window_pane>();
            unsafe {
                std::ptr::write(&raw mut (*wp).id, PaneId::new(id));
                std::ptr::write(
                    &raw mut (*wp).offset,
                    window_pane_offset {
                        used: 0,
                    },
                );
            }
            let _ = ManuallyDrop::new(storage);
            wp
        }

        #[test]
        fn allocation_failure_child() {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            let site = current_site().expect("control allocation child missing site");
            open_child_log();

            match site {
                Site::DeferredHolder | Site::State => {
                    arm_interposer();
                    let cs = unsafe { control_state_new() };
                    assert!(!cs.is_null(), "control_state_new returned null");
                    mark_proceeded();
                }
                Site::LineHolder => {
                    let cs = unsafe { control_state_new() };
                    let line = MARKER
                        .as_bytes()
                        .to_vec();
                    arm_interposer();
                    let cb = unsafe { control_append_block(cs, 0 as size_t, Some(line)) };
                    assert!(!cb.is_null(), "line holder was not linked");
                    assert!(
                        unsafe {
                            (*cs)
                                .all_blocks
                                .tqh_first
                        } == cb,
                        "a refused line holder still linked a block"
                    );
                    mark_proceeded();
                }
                Site::Block => {
                    let cs = unsafe { control_state_new() };
                    arm_interposer();
                    let cb = unsafe { control_append_block(cs, 12 as size_t, None) };
                    assert!(!cb.is_null(), "block was not linked");
                    assert!(
                        unsafe {
                            (*cs)
                                .all_blocks
                                .tqh_first
                        } == cb,
                        "a refused block still linked itself"
                    );
                    mark_proceeded();
                }
                Site::Reserve => {
                    let cs = unsafe { control_state_new() };
                    let c = notify_client(cs);
                    unsafe {
                        control_notify_fmt(c, |line| {
                            line.bytes(MARKER.as_bytes());
                        });
                    }
                    assert_eq!(
                        unsafe {
                            (*cs)
                                .deferred
                                .len()
                        },
                        1,
                        "deferred notify did not queue the line"
                    );
                    mark_proceeded();
                }
                // The pane itself and the registry that takes it are refused by size,
                // so one child arm covers both: 64 bytes is the pane, the capacity is
                // the registry.
                Site::Pane | Site::PaneRegistry => {
                    let cs = unsafe { control_state_new() };
                    let c = control_client(cs);
                    let wp = registration_pane(7);
                    arm_interposer();
                    let cp = unsafe { control_add_pane(c, wp) };
                    assert!(!cp.is_null(), "pane was not registered");
                    assert_eq!(unsafe { (*cp).pane }, 7, "wrong pane was registered");
                    mark_proceeded();
                }
                Site::WindowRegistry => {
                    let cs = unsafe { control_state_new() };
                    let c = control_client(cs);
                    arm_interposer();
                    unsafe { control_set_window_size(c, 3, 80, 24) };
                    let mut sx: u_int = 0;
                    let mut sy: u_int = 0;
                    assert_eq!(
                        unsafe { control_get_window_size(c, 3, &raw mut sx, &raw mut sy) },
                        1,
                        "window size was not registered"
                    );
                    assert_eq!((sx, sy), (80, 24), "wrong window size was registered");
                    mark_proceeded();
                }
            }
        }
    }
}
