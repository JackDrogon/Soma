//! One event's named values, owned by the payload that carries them.
//!
//! tmux kept these in a red-black tree of `xcalloc`ed items whose names came
//! from `xstrdup` and whose string values came from `xvasprintf`, and handed
//! consumers raw item pointers to walk. The payload now owns its items
//! outright: a sorted vector of native items, each holding the one value it is
//! responsible for releasing. `strcmp` ordered names by unsigned byte, which is
//! what `[u8]` ordering does, so consumers still read the items in the same
//! order.
//!
//! Item storage is private. A consumer either names a value or walks the
//! payload through [`event_payload_visit_public`]; no item pointer leaves this
//! module, so an item never outlives the payload that owns it. The payload
//! itself is a plain Rust type: the handle a consumer holds points at the same
//! storage the items live in, so nothing casts between a handle and its items.
//!
//! Allocation keeps the policy the C it replaces had: there is no half-built
//! payload worth keeping, so a refused allocation is fatal under the same
//! diagnostic `xcalloc`, `xstrdup` and `xvasprintf` reported.

use crate::app::log::fatal;
use crate::app::server_client::client;
use crate::app::server_client::server_client_unref;
pub use crate::command::cmd_find::cmd_find_state;
use crate::platform::bytes::{
    ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes,
};
use core::ffi::{c_char, c_int, c_void};
use std::ffi::{CStr, CString};

use super::{events_out_of_memory, events_own_c_string};

pub use crate::format::format_tree;
use crate::format::{format_add, format_add_owned};
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink, winlinks};

unsafe extern "C" {
    unsafe fn cmd_find_clear_state(_: *mut cmd_find_state, _: ::core::ffi::c_int);
    unsafe fn cmd_find_valid_state(_: *mut cmd_find_state) -> ::core::ffi::c_int;
    unsafe fn cmd_find_from_session(_: *mut cmd_find_state, _: *mut session, _: ::core::ffi::c_int);
    unsafe fn cmd_find_from_winlink(_: *mut cmd_find_state, _: *mut winlink, _: ::core::ffi::c_int);
    unsafe fn cmd_find_from_session_window(
        _: *mut cmd_find_state,
        _: *mut session,
        _: *mut window,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_find_from_winlink_pane(
        _: *mut cmd_find_state,
        _: *mut winlink,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    );
    unsafe fn cmd_find_from_pane(
        _: *mut cmd_find_state,
        _: *mut window_pane,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn cmd_find_from_nothing(
        _: *mut cmd_find_state,
        _: ::core::ffi::c_int,
    ) -> ::core::ffi::c_int;
    unsafe fn winlink_find_by_index(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn window_has_pane(_: *mut window, _: *mut window_pane) -> ::core::ffi::c_int;
    unsafe fn window_add_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn window_remove_ref(_: *mut window, _: *const ::core::ffi::c_char);
    unsafe fn window_pane_add_ref(_: *mut window_pane, _: *const ::core::ffi::c_char);
    unsafe fn window_pane_remove_ref(_: *mut window_pane, _: *const ::core::ffi::c_char);
    unsafe fn session_alive(_: *mut session) -> ::core::ffi::c_int;
    unsafe fn session_add_ref(_: *mut session, _: *const ::core::ffi::c_char);
    unsafe fn session_remove_ref(_: *mut session, _: *const ::core::ffi::c_char);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
}
pub use crate::platform::libc_bindings::NULL;
pub use crate::platform::libc_bindings::{time_t, u_int};

/// The `from` strings the reference counters log. They name the payload step
/// that took or released the reference, so a leak is attributable.
const SET_TARGET: &CStr = c"event_payload_set_target";
const FREE_TARGET: &CStr = c"event_payload_free_target";
const SET_SESSION: &CStr = c"event_payload_set_session";
const SET_WINDOW: &CStr = c"event_payload_set_window";
const SET_PANE: &CStr = c"event_payload_set_pane";
const FREE_VALUE: &CStr = c"event_payload_free_value";

/// One event's items and the target the event happened to.
///
/// The type is nameable outside this module so a consumer can hold a payload,
/// but its storage is not: items are reached by name or by a walk, never by
/// reading this struct.
pub struct event_payload {
    /// Items in name order, which is the order every consumer reads them in.
    items: Vec<PayloadItem>,
    target: cmd_find_state,
}

struct PayloadItem {
    name: CString,
    value: PayloadValue,
}

impl PayloadItem {
    /// Whether a consumer may see this item. A leading `_` marks the items a
    /// payload carries for the dispatcher itself, such as `_cmdq_item` and
    /// `_hooks_monitor`.
    fn is_public(&self) -> bool {
        self.name.as_bytes().first() != Some(&b'_')
    }
}

/// A payload item's value, together with the one reference or allocation that
/// item is responsible for releasing.
enum PayloadValue {
    String(CString),
    Time(time_t),
    Int(c_int),
    Uint(u_int),
    Client(*mut client),
    Session(*mut session),
    Window(*mut window),
    Pane(*mut window_pane),
    Pointer {
        ptr: *mut c_void,
        free_cb: event_payload_free_cb,
    },
}

/// Releases a pointer item's value. Every caller is in this crate, so this is
/// an ordinary Rust function rather than a C callback.
///
/// `None` means the pointer is borrowed from its real owner and the payload
/// releases nothing.
pub type event_payload_free_cb = Option<fn(*mut c_void)>;

/// Releasing a value is what makes an item's reference count balance, so it
/// happens exactly once: when the item is replaced, or when the payload is
/// freed.
impl Drop for PayloadValue {
    fn drop(&mut self) {
        match self {
            Self::Client(c) => unsafe { server_client_unref(*c) },
            Self::Session(s) => unsafe { session_remove_ref(*s, FREE_VALUE.as_ptr()) },
            Self::Window(w) => unsafe { window_remove_ref(*w, FREE_VALUE.as_ptr()) },
            Self::Pane(wp) => unsafe { window_pane_remove_ref(*wp, FREE_VALUE.as_ptr()) },
            Self::Pointer { ptr, free_cb } => {
                if let Some(free) = *free_cb {
                    free(*ptr);
                }
            }
            Self::String(_) | Self::Time(_) | Self::Int(_) | Self::Uint(_) => {}
        }
    }
}

/// Builds one run of raw payload bytes under `xvasprintf`'s policy: there is no
/// partial value worth showing, so a refused allocation is fatal.
fn payload_build_bytes(build: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
    try_build_bytes(build).unwrap_or_else(|_| unsafe { fatal(c"xvasprintf".as_ptr()) })
}

pub(crate) unsafe fn event_payload_create() -> *mut event_payload {
    let mut payload = Box::try_new(event_payload {
        items: Vec::new(),
        target: ::core::mem::zeroed(),
    })
    .unwrap_or_else(|_| events_out_of_memory(::core::mem::size_of::<event_payload>()));
    cmd_find_clear_state(&raw mut payload.target, 0 as ::core::ffi::c_int);
    Box::into_raw(payload)
}

pub(crate) unsafe fn event_payload_free(ep: *mut event_payload) {
    let mut payload = Box::from_raw(ep);
    // Items release their references in name order, as the tree walk did,
    // before the target releases its own.
    payload.items.clear();
    payload_free_target(&raw mut payload.target);
}

unsafe fn payload_free_target(target: *mut cmd_find_state) {
    if !(*target).s.is_null() {
        session_remove_ref((*target).s, FREE_TARGET.as_ptr());
    }
    if !(*target).w.is_null() {
        window_remove_ref((*target).w, FREE_TARGET.as_ptr());
    }
    if !(*target).wp.is_null() {
        window_pane_remove_ref((*target).wp, FREE_TARGET.as_ptr());
    }
    cmd_find_clear_state(target, 0 as ::core::ffi::c_int);
}

pub(crate) unsafe fn event_payload_set_target(ep: *mut event_payload, fs: *mut cmd_find_state) {
    let target: *mut cmd_find_state = &raw mut (*ep).target;
    payload_free_target(target);
    if !(*fs).s.is_null() {
        session_add_ref((*fs).s, SET_TARGET.as_ptr());
        (*target).s = (*fs).s;
    }
    if !(*fs).wl.is_null() {
        (*target).idx = (*(*fs).wl).idx;
        if (*target).s.is_null() {
            session_add_ref((*(*fs).wl).session, SET_TARGET.as_ptr());
            (*target).s = (*(*fs).wl).session as *mut session;
        }
    } else {
        (*target).idx = -1 as ::core::ffi::c_int;
    }
    if !(*fs).w.is_null() {
        window_add_ref((*fs).w, SET_TARGET.as_ptr());
        (*target).w = (*fs).w;
    } else if !(*fs).wl.is_null() {
        window_add_ref((*(*fs).wl).window, SET_TARGET.as_ptr());
        (*target).w = (*(*fs).wl).window;
    }
    if !(*fs).wp.is_null() {
        window_pane_add_ref((*fs).wp, SET_TARGET.as_ptr());
        (*target).wp = (*fs).wp;
    }
}

pub(crate) unsafe fn event_payload_get_target(
    ep: *mut event_payload,
    fs: *mut cmd_find_state,
) -> ::core::ffi::c_int {
    let t: *mut cmd_find_state = &raw mut (*ep).target;
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let flags: ::core::ffi::c_int = (*fs).flags;
    if (*t).idx != -1 as ::core::ffi::c_int
        && !(*t).s.is_null()
        && !(*t).w.is_null()
        && session_alive((*t).s) != 0
    {
        wl = winlink_find_by_index(&raw mut (*(*t).s).windows, (*t).idx);
        if !wl.is_null() && (*wl).window != (*t).w {
            wl = ::core::ptr::null_mut::<winlink>();
        }
    }
    cmd_find_clear_state(fs, flags);
    (*fs).s = (*t).s;
    (*fs).w = (*t).w;
    (*fs).wp = (*t).wp;
    (*fs).wl = wl;
    (*fs).idx = if !wl.is_null() {
        (*wl).idx
    } else {
        -1 as ::core::ffi::c_int
    };
    if cmd_find_valid_state(fs) != 0 {
        return 1 as ::core::ffi::c_int;
    }
    if !wl.is_null() && !(*t).wp.is_null() && window_has_pane((*wl).window, (*t).wp) != 0 {
        cmd_find_from_winlink_pane(fs, wl, (*t).wp, flags);
        if cmd_find_valid_state(fs) != 0 {
            return 1 as ::core::ffi::c_int;
        }
    }
    if !(*t).wp.is_null()
        && cmd_find_from_pane(fs, (*t).wp, flags) == 0 as ::core::ffi::c_int
        && cmd_find_valid_state(fs) != 0
    {
        return 1 as ::core::ffi::c_int;
    }
    if !wl.is_null() {
        cmd_find_from_winlink(fs, wl, flags);
        if cmd_find_valid_state(fs) != 0 {
            return 1 as ::core::ffi::c_int;
        }
    }
    if !(*t).s.is_null()
        && !(*t).w.is_null()
        && session_alive((*t).s) != 0
        && cmd_find_from_session_window(fs, (*t).s, (*t).w, flags) == 0 as ::core::ffi::c_int
        && cmd_find_valid_state(fs) != 0
    {
        return 1 as ::core::ffi::c_int;
    }
    if !(*t).s.is_null() && session_alive((*t).s) != 0 {
        cmd_find_from_session(fs, (*t).s, flags);
        if cmd_find_valid_state(fs) != 0 {
            return 1 as ::core::ffi::c_int;
        }
    }
    if cmd_find_from_nothing(fs, flags) == 0 as ::core::ffi::c_int {
        return 1 as ::core::ffi::c_int;
    }
    cmd_find_clear_state(fs, flags);
    return 0 as ::core::ffi::c_int;
}

/// Stores `value` under `name`, replacing whatever was there.
unsafe fn payload_set(ep: *mut event_payload, name: *const c_char, value: PayloadValue) {
    let name = events_own_c_string(CStr::from_ptr(name));

    // Step 1: install the new value and take the replaced one out of the
    // payload.
    let replaced = payload_install(&mut *ep, name, value);

    // Step 2: release it only once the payload is no longer borrowed, so a
    // pointer's free callback cannot reach a payload that is mid-update.
    drop(replaced);
}

fn payload_install(
    payload: &mut event_payload,
    name: CString,
    value: PayloadValue,
) -> Option<PayloadValue> {
    match payload
        .items
        .binary_search_by(|item| item.name.as_bytes().cmp(name.as_bytes()))
    {
        Ok(slot) => Some(::core::mem::replace(&mut payload.items[slot].value, value)),
        Err(slot) => {
            payload.items.try_reserve(1).unwrap_or_else(|_| unsafe {
                events_out_of_memory(::core::mem::size_of::<PayloadItem>())
            });
            payload.items.insert(slot, PayloadItem { name, value });
            None
        }
    }
}

/// The value stored under `name`, borrowed from the payload for as long as the
/// caller holds it.
unsafe fn payload_find<'a>(
    payload: &'a event_payload,
    name: *const c_char,
) -> Option<&'a PayloadValue> {
    let name = CStr::from_ptr(name).to_bytes();
    payload
        .items
        .binary_search_by(|item| item.name.as_bytes().cmp(name))
        .ok()
        .map(|slot| &payload.items[slot].value)
}

/// Stores the string a caller builds.
///
/// The value used to come from `xvasprintf`, so it still ends at its first NUL
/// and a refused allocation is fatal under the same diagnostic.
pub(crate) unsafe fn event_payload_set_string(
    ep: *mut event_payload,
    name: *const c_char,
    build: impl FnOnce(&mut ByteWriter),
) {
    payload_set(
        ep,
        name,
        PayloadValue::String(build_c_string_or_fatal(build)),
    );
}

pub(crate) unsafe fn event_payload_set_time(
    ep: *mut event_payload,
    name: *const c_char,
    value: time_t,
) {
    payload_set(ep, name, PayloadValue::Time(value));
}

pub(crate) unsafe fn event_payload_set_int(
    ep: *mut event_payload,
    name: *const c_char,
    value: ::core::ffi::c_int,
) {
    payload_set(ep, name, PayloadValue::Int(value));
}

pub(crate) unsafe fn event_payload_set_uint(
    ep: *mut event_payload,
    name: *const c_char,
    value: u_int,
) {
    payload_set(ep, name, PayloadValue::Uint(value));
}

pub(crate) unsafe fn event_payload_set_client(
    ep: *mut event_payload,
    name: *const c_char,
    c: *mut client,
) {
    (*c).references += 1;
    payload_set(ep, name, PayloadValue::Client(c));
}

pub(crate) unsafe fn event_payload_set_session(
    ep: *mut event_payload,
    name: *const c_char,
    s: *mut session,
) {
    session_add_ref(s, SET_SESSION.as_ptr());
    payload_set(ep, name, PayloadValue::Session(s));
}

pub(crate) unsafe fn event_payload_set_window(
    ep: *mut event_payload,
    name: *const c_char,
    w: *mut window,
) {
    window_add_ref(w, SET_WINDOW.as_ptr());
    payload_set(ep, name, PayloadValue::Window(w));
}

pub(crate) unsafe fn event_payload_set_pane(
    ep: *mut event_payload,
    name: *const c_char,
    wp: *mut window_pane,
) {
    window_pane_add_ref(wp, SET_PANE.as_ptr());
    payload_set(ep, name, PayloadValue::Pane(wp));
}

pub(crate) unsafe fn event_payload_set_pointer(
    ep: *mut event_payload,
    name: *const c_char,
    ptr: *mut c_void,
    free_cb: event_payload_free_cb,
) {
    payload_set(ep, name, PayloadValue::Pointer { ptr, free_cb });
}

/// The stored string, valid for as long as the payload keeps this item.
pub(crate) unsafe fn event_payload_get_string(
    ep: *mut event_payload,
    name: *const c_char,
) -> *const c_char {
    match payload_find(&*ep, name) {
        Some(PayloadValue::String(value)) => value.as_ptr(),
        _ => ::core::ptr::null::<c_char>(),
    }
}

pub(crate) unsafe fn event_payload_get_time(ep: *mut event_payload, name: *const c_char) -> time_t {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Time(value)) => *value,
        _ => 0 as time_t,
    }
}

pub(crate) unsafe fn event_payload_get_int(
    ep: *mut event_payload,
    name: *const c_char,
    value: *mut ::core::ffi::c_int,
) -> ::core::ffi::c_int {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Int(number)) => {
            *value = *number;
            0 as ::core::ffi::c_int
        }
        _ => -1 as ::core::ffi::c_int,
    }
}

pub(crate) unsafe fn event_payload_get_uint(
    ep: *mut event_payload,
    name: *const c_char,
    value: *mut u_int,
) -> ::core::ffi::c_int {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Uint(number)) => {
            *value = *number;
            0 as ::core::ffi::c_int
        }
        _ => -1 as ::core::ffi::c_int,
    }
}

pub(crate) unsafe fn event_payload_get_client(
    ep: *mut event_payload,
    name: *const c_char,
) -> *mut client {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Client(c)) => *c,
        _ => ::core::ptr::null_mut::<client>(),
    }
}

pub(crate) unsafe fn event_payload_get_session(
    ep: *mut event_payload,
    name: *const c_char,
) -> *mut session {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Session(s)) => *s,
        _ => ::core::ptr::null_mut::<session>(),
    }
}

pub(crate) unsafe fn event_payload_get_window(
    ep: *mut event_payload,
    name: *const c_char,
) -> *mut window {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Window(w)) => *w,
        _ => ::core::ptr::null_mut::<window>(),
    }
}

pub(crate) unsafe fn event_payload_get_pane(
    ep: *mut event_payload,
    name: *const c_char,
) -> *mut window_pane {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Pane(wp)) => *wp,
        _ => ::core::ptr::null_mut::<window_pane>(),
    }
}

pub(crate) unsafe fn event_payload_get_pointer(
    ep: *mut event_payload,
    name: *const c_char,
) -> *mut c_void {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Pointer { ptr, .. }) => *ptr,
        _ => NULL,
    }
}

/// Appends the bytes this value prints as.
unsafe fn payload_append_value(out: &mut ByteWriter, value: &PayloadValue) {
    match value {
        PayloadValue::String(text) => out.bytes(text.as_bytes()),
        PayloadValue::Time(time) => write!(out, "{time}"),
        PayloadValue::Int(number) => write!(out, "{number}"),
        PayloadValue::Uint(number) => write!(out, "{number}"),
        PayloadValue::Client(c) => out.c_str((**c).name),
        // The id types already carry the `$`, `@` and `%` sigils a consumer
        // reads them by.
        PayloadValue::Session(s) => write!(out, "{}", (**s).id),
        PayloadValue::Window(w) => write!(out, "{}", (**w).id),
        PayloadValue::Pane(wp) => write!(out, "{}", (**wp).id),
        PayloadValue::Pointer { ptr, .. } => payload_append_pointer(out, *ptr),
    }
}

fn payload_append_pointer(out: &mut ByteWriter, pointer: *mut c_void) {
    if pointer.is_null() {
        out.bytes(b"(nil)");
    } else {
        write!(out, "{pointer:p}");
    }
}

unsafe fn payload_value_bytes(value: &PayloadValue) -> Vec<u8> {
    payload_build_bytes(|out| payload_append_value(out, value))
}

/// The printed value as a string the caller owns, or `None` when the payload
/// has no item under that name.
///
/// A missing item and an item that prints as nothing stay distinguishable, as
/// they were when this returned `NULL` against `xmemdup("")`. The value ends at
/// its first NUL, which is where the `char *` this replaces ended.
pub(crate) unsafe fn event_payload_print(
    ep: *mut event_payload,
    name: *const c_char,
) -> Option<CString> {
    let value = payload_find(&*ep, name)?;
    Some(build_c_string_or_fatal(|out| {
        payload_append_value(out, value)
    }))
}

/// Visits every item a consumer may see, in name order.
///
/// Each item is reported as its name and the bytes a `%s` of its value
/// produced, which is what the item pointers this replaces were only ever used
/// for. The payload is borrowed shared for the walk: `visit` reports an item,
/// it does not change the payload the item came from.
pub(crate) unsafe fn event_payload_visit_public(
    ep: *mut event_payload,
    mut visit: impl FnMut(&CStr, &[u8]),
) {
    for item in &(*ep).items {
        if !item.is_public() {
            continue;
        }
        let printed = payload_value_bytes(&item.value);
        visit(item.name.as_c_str(), c_string_bytes(&printed));
    }
}

pub(crate) unsafe fn event_payload_add_formats(
    ep: *mut event_payload,
    ft: *mut format_tree,
    prefix: *const c_char,
) {
    let prefix = if prefix.is_null() {
        b"".as_slice()
    } else {
        CStr::from_ptr(prefix).to_bytes()
    };
    for item in &(*ep).items {
        if !item.is_public() {
            continue;
        }
        let key = item.name.as_bytes();
        let name = build_c_string_or_fatal(|out| {
            out.bytes(prefix);
            out.bytes(key);
        });
        let value = build_c_string_or_fatal(|out| payload_append_value(out, &item.value));
        format_add_owned(ft, name.as_ptr(), value);

        // A session or window is published by id, which does not carry the
        // name a user typed, so that goes beside it.
        let object_name = match &item.value {
            PayloadValue::Session(s) => (**s).name,
            PayloadValue::Window(w) => (**w).name,
            _ => continue,
        };
        let name = build_c_string_or_fatal(|out| {
            out.bytes(prefix);
            out.bytes(key);
            out.bytes(b"_name");
        });
        format_add(ft, name.as_ptr(), |message| message.c_str(object_name));
    }
}

unsafe fn payload_log_bytes(ep: *mut event_payload) -> Vec<u8> {
    payload_build_bytes(|out| {
        for (index, item) in (*ep).items.iter().enumerate() {
            if index != 0 {
                out.bytes(b", ");
            }
            out.bytes(item.name.as_bytes());
            out.bytes(b"=");
            payload_append_value(out, &item.value);
        }
    })
}

/// Logs the whole payload behind a caller-built prefix.
///
/// The prefix used to come from `xvasprintf`, so it ends at its first NUL. The
/// items are logged by length instead, because a value may contain a NUL that
/// `%s` would cut.
pub(crate) unsafe fn event_payload_log(
    ep: *mut event_payload,
    prefix: impl FnOnce(&mut ByteWriter),
) {
    let prefix = build_c_string_or_fatal(prefix);
    let bytes = payload_log_bytes(ep);
    log_debug(
        c"%s%.*s".as_ptr(),
        prefix.as_ptr(),
        bytes.len() as ::core::ffi::c_int,
        bytes.as_ptr().cast::<c_char>(),
    );
}

#[cfg(test)]
mod allocation_tests;
#[cfg(test)]
mod tests;
