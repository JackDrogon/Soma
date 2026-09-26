//! One event's named values, owned by the payload that carries them.
//!
//! tmux kept these in a btree of `xcalloc`ed items whose names came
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

use crate::app::log::{fatal, log_debug};
use crate::app::server_client::client;
use crate::app::server_client::server_client_unref;
pub use crate::command::cmd_find::cmd_find_state;
use crate::command::cmd_find::{
    FindFlags, cmd_find_clear_state, cmd_find_from_nothing, cmd_find_from_pane, cmd_find_from_session,
    cmd_find_from_session_window, cmd_find_from_winlink, cmd_find_from_winlink_pane, cmd_find_valid_state,
};
use crate::platform::bytes::{ByteWriter, build_c_string_or_fatal, c_string_bytes, try_build_bytes};
use core::ffi::{c_char, c_int, c_void};
use std::ffi::{CStr, CString};

use super::{events_out_of_memory, events_own_c_string};

pub use crate::format::format_tree;
use crate::format::{format_add, format_add_owned};
pub use crate::mux::session::session;
use crate::mux::session::{session_add_ref, session_alive, session_remove_ref};
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_add_ref, window_has_pane, window_pane_add_ref, window_pane_remove_ref, window_remove_ref,
    winlink_find_by_index,
};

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
        self.name
            .as_bytes()
            .first()
            != Some(&b'_')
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
            Self::Pointer {
                ptr,
                free_cb,
            } => {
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
    cmd_find_clear_state(&raw mut payload.target, FindFlags::empty());
    Box::into_raw(payload)
}

pub(crate) unsafe fn event_payload_free(ep: *mut event_payload) {
    let mut payload = Box::from_raw(ep);
    // Items release their references in name order, as the tree walk did,
    // before the target releases its own.
    payload
        .items
        .clear();
    payload_free_target(&raw mut payload.target);
}

unsafe fn payload_free_target(target: *mut cmd_find_state) {
    if !(*target)
        .s
        .is_null()
    {
        session_remove_ref((*target).s, FREE_TARGET.as_ptr());
    }
    if !(*target)
        .w
        .is_null()
    {
        window_remove_ref((*target).w, FREE_TARGET.as_ptr());
    }
    if !(*target)
        .wp
        .is_null()
    {
        window_pane_remove_ref((*target).wp, FREE_TARGET.as_ptr());
    }
    cmd_find_clear_state(target, FindFlags::empty());
}

pub(crate) unsafe fn event_payload_set_target(ep: *mut event_payload, fs: *mut cmd_find_state) {
    let target: *mut cmd_find_state = &raw mut (*ep).target;
    payload_free_target(target);
    if !(*fs)
        .s
        .is_null()
    {
        session_add_ref((*fs).s, SET_TARGET.as_ptr());
        (*target).s = (*fs).s;
    }
    if !(*fs)
        .wl
        .is_null()
    {
        (*target).idx = (*(*fs).wl).idx;
        if (*target)
            .s
            .is_null()
        {
            session_add_ref((*(*fs).wl).session, SET_TARGET.as_ptr());
            (*target).s = (*(*fs).wl).session as *mut session;
        }
    } else {
        (*target).idx = -1 as ::core::ffi::c_int;
    }
    if !(*fs)
        .w
        .is_null()
    {
        window_add_ref((*fs).w, SET_TARGET.as_ptr());
        (*target).w = (*fs).w;
    } else if !(*fs)
        .wl
        .is_null()
    {
        window_add_ref((*(*fs).wl).window, SET_TARGET.as_ptr());
        (*target).w = (*(*fs).wl).window;
    }
    if !(*fs)
        .wp
        .is_null()
    {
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
    let flags: FindFlags = (*fs).flags;
    if (*t).idx != -1 as ::core::ffi::c_int
        && !(*t)
            .s
            .is_null()
        && !(*t)
            .w
            .is_null()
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
    if !wl.is_null()
        && !(*t)
            .wp
            .is_null()
        && window_has_pane((*wl).window, (*t).wp) != 0
    {
        cmd_find_from_winlink_pane(fs, wl, (*t).wp, flags);
        if cmd_find_valid_state(fs) != 0 {
            return 1 as ::core::ffi::c_int;
        }
    }
    if !(*t)
        .wp
        .is_null()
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
    if !(*t)
        .s
        .is_null()
        && !(*t)
            .w
            .is_null()
        && session_alive((*t).s) != 0
        && cmd_find_from_session_window(fs, (*t).s, (*t).w, flags) == 0 as ::core::ffi::c_int
        && cmd_find_valid_state(fs) != 0
    {
        return 1 as ::core::ffi::c_int;
    }
    if !(*t)
        .s
        .is_null()
        && session_alive((*t).s) != 0
    {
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

fn payload_install(payload: &mut event_payload, name: CString, value: PayloadValue) -> Option<PayloadValue> {
    match payload
        .items
        .binary_search_by(|item| {
            item.name
                .as_bytes()
                .cmp(name.as_bytes())
        }) {
        Ok(slot) => Some(::core::mem::replace(&mut payload.items[slot].value, value)),
        Err(slot) => {
            payload
                .items
                .try_reserve(1)
                .unwrap_or_else(|_| unsafe { events_out_of_memory(::core::mem::size_of::<PayloadItem>()) });
            payload
                .items
                .insert(
                    slot,
                    PayloadItem {
                        name,
                        value,
                    },
                );
            None
        }
    }
}

/// The value stored under `name`, borrowed from the payload for as long as the
/// caller holds it.
unsafe fn payload_find<'a>(payload: &'a event_payload, name: *const c_char) -> Option<&'a PayloadValue> {
    let name = CStr::from_ptr(name).to_bytes();
    payload
        .items
        .binary_search_by(|item| {
            item.name
                .as_bytes()
                .cmp(name)
        })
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
    payload_set(ep, name, PayloadValue::String(build_c_string_or_fatal(build)));
}

pub(crate) unsafe fn event_payload_set_time(ep: *mut event_payload, name: *const c_char, value: time_t) {
    payload_set(ep, name, PayloadValue::Time(value));
}

pub(crate) unsafe fn event_payload_set_int(
    ep: *mut event_payload,
    name: *const c_char,
    value: ::core::ffi::c_int,
) {
    payload_set(ep, name, PayloadValue::Int(value));
}

pub(crate) unsafe fn event_payload_set_uint(ep: *mut event_payload, name: *const c_char, value: u_int) {
    payload_set(ep, name, PayloadValue::Uint(value));
}

pub(crate) unsafe fn event_payload_set_client(ep: *mut event_payload, name: *const c_char, c: *mut client) {
    (*c).references += 1;
    payload_set(ep, name, PayloadValue::Client(c));
}

pub(crate) unsafe fn event_payload_set_session(ep: *mut event_payload, name: *const c_char, s: *mut session) {
    session_add_ref(s, SET_SESSION.as_ptr());
    payload_set(ep, name, PayloadValue::Session(s));
}

pub(crate) unsafe fn event_payload_set_window(ep: *mut event_payload, name: *const c_char, w: *mut window) {
    window_add_ref(w, SET_WINDOW.as_ptr());
    payload_set(ep, name, PayloadValue::Window(w));
}

pub(crate) unsafe fn event_payload_set_pane(ep: *mut event_payload, name: *const c_char, wp: *mut window_pane) {
    window_pane_add_ref(wp, SET_PANE.as_ptr());
    payload_set(ep, name, PayloadValue::Pane(wp));
}

pub(crate) unsafe fn event_payload_set_pointer(
    ep: *mut event_payload,
    name: *const c_char,
    ptr: *mut c_void,
    free_cb: event_payload_free_cb,
) {
    payload_set(
        ep,
        name,
        PayloadValue::Pointer {
            ptr,
            free_cb,
        },
    );
}

/// The stored string, valid for as long as the payload keeps this item.
pub(crate) unsafe fn event_payload_get_string(ep: *mut event_payload, name: *const c_char) -> *const c_char {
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

pub(crate) unsafe fn event_payload_get_client(ep: *mut event_payload, name: *const c_char) -> *mut client {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Client(c)) => *c,
        _ => ::core::ptr::null_mut::<client>(),
    }
}

pub(crate) unsafe fn event_payload_get_session(ep: *mut event_payload, name: *const c_char) -> *mut session {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Session(s)) => *s,
        _ => ::core::ptr::null_mut::<session>(),
    }
}

pub(crate) unsafe fn event_payload_get_window(ep: *mut event_payload, name: *const c_char) -> *mut window {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Window(w)) => *w,
        _ => ::core::ptr::null_mut::<window>(),
    }
}

pub(crate) unsafe fn event_payload_get_pane(ep: *mut event_payload, name: *const c_char) -> *mut window_pane {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Pane(wp)) => *wp,
        _ => ::core::ptr::null_mut::<window_pane>(),
    }
}

pub(crate) unsafe fn event_payload_get_pointer(ep: *mut event_payload, name: *const c_char) -> *mut c_void {
    match payload_find(&*ep, name) {
        Some(PayloadValue::Pointer {
            ptr,
            ..
        }) => *ptr,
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
        PayloadValue::Pointer {
            ptr,
            ..
        } => payload_append_pointer(out, *ptr),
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
pub(crate) unsafe fn event_payload_print(ep: *mut event_payload, name: *const c_char) -> Option<CString> {
    let value = payload_find(&*ep, name)?;
    Some(build_c_string_or_fatal(|out| payload_append_value(out, value)))
}

/// Visits every item a consumer may see, in name order.
///
/// Each item is reported as its name and the bytes a `%s` of its value
/// produced, which is what the item pointers this replaces were only ever used
/// for. The payload is borrowed shared for the walk: `visit` reports an item,
/// it does not change the payload the item came from.
pub(crate) unsafe fn event_payload_visit_public(ep: *mut event_payload, mut visit: impl FnMut(&CStr, &[u8])) {
    for item in &(*ep).items {
        if !item.is_public() {
            continue;
        }
        let printed = payload_value_bytes(&item.value);
        visit(
            item.name
                .as_c_str(),
            c_string_bytes(&printed),
        );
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
        let key = item
            .name
            .as_bytes();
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
        for (index, item) in (*ep)
            .items
            .iter()
            .enumerate()
        {
            if index != 0 {
                out.bytes(b", ");
            }
            out.bytes(
                item.name
                    .as_bytes(),
            );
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
pub(crate) unsafe fn event_payload_log(ep: *mut event_payload, prefix: impl FnOnce(&mut ByteWriter)) {
    let prefix = build_c_string_or_fatal(prefix);
    let bytes = payload_log_bytes(ep);
    log_debug(
        c"%s%.*s".as_ptr(),
        prefix.as_ptr(),
        bytes.len() as ::core::ffi::c_int,
        bytes
            .as_ptr()
            .cast::<c_char>(),
    );
}

#[cfg(test)]
mod tests {
    //! What a payload keeps, what it replaces, and what it releases.
    //!
    //! The reference-counted variants are driven against objects that carry only
    //! the fields the payload reads, so a count can be observed without standing up
    //! a session tree. Their counts start above zero: reaching zero is the owning
    //! module's business, not the payload's.

    use std::ffi::{CStr, CString};
    use std::mem::{ManuallyDrop, MaybeUninit};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::mux::{PaneId, SessionId};

    use super::*;

    /// Objects the payload paths can read without constructing the rest of one.
    /// Only the fields those paths touch are written, and the box is leaked so Drop
    /// never runs on the uninitialised remainder.
    fn test_session(id: u_int, name: &'static CStr, references: c_int) -> *mut session {
        let mut storage = Box::new(MaybeUninit::<session>::uninit());
        let s = storage
            .as_mut_ptr()
            .cast::<session>();
        unsafe {
            (&raw mut (*s).id).write(SessionId::new(id));
            (&raw mut (*s).name).write(
                name.as_ptr()
                    .cast_mut(),
            );
            (&raw mut (*s).references).write(references);
        }
        let _ = ManuallyDrop::new(storage);
        s
    }

    fn test_pane(id: u_int, references: c_int) -> *mut window_pane {
        let mut storage = Box::new(MaybeUninit::<window_pane>::uninit());
        let wp = storage
            .as_mut_ptr()
            .cast::<window_pane>();
        unsafe {
            (&raw mut (*wp).id).write(PaneId::new(id));
            (&raw mut (*wp).references).write(references);
        }
        let _ = ManuallyDrop::new(storage);
        wp
    }

    fn test_client(name: &'static CStr, references: c_int) -> *mut client {
        let mut storage = Box::new(MaybeUninit::<client>::uninit());
        let c = storage
            .as_mut_ptr()
            .cast::<client>();
        unsafe {
            (&raw mut (*c).name).write(
                name.as_ptr()
                    .cast_mut(),
            );
            (&raw mut (*c).references).write(references);
        }
        let _ = ManuallyDrop::new(storage);
        c
    }

    /// What a named item prints as. The payload hands the value over, so it is
    /// released by going out of scope here rather than by a free the caller owes.
    unsafe fn printed_bytes(ep: *mut event_payload, name: *const c_char) -> Vec<u8> {
        event_payload_print(ep, name)
            .expect("the payload has an item under this name")
            .into_bytes()
    }

    unsafe fn visited(ep: *mut event_payload) -> Vec<(CString, Vec<u8>)> {
        let mut items = Vec::new();
        event_payload_visit_public(ep, |name, value| {
            items.push((name.to_owned(), value.to_vec()));
        });
        items
    }

    #[test]
    fn payload_printing_preserves_raw_empty_scalar_and_key_order_bytes() {
        unsafe {
            let ep = event_payload_create();
            let raw = [0xff_u8, b'=', 0];

            event_payload_set_uint(ep, c"z".as_ptr(), u_int::MAX);
            event_payload_set_string(ep, c"raw".as_ptr(), |value| value.bytes(&raw));
            event_payload_set_time(ep, c"middle".as_ptr(), time_t::MIN);
            event_payload_set_string(ep, c"empty".as_ptr(), |_| {});
            event_payload_set_int(ep, c"a".as_ptr(), c_int::MIN);
            event_payload_set_pointer(ep, c"pointer".as_ptr(), 0x1234_usize as *mut c_void, None);
            event_payload_set_pointer(ep, c"null".as_ptr(), NULL, None);

            assert_eq!(printed_bytes(ep, c"raw".as_ptr()), &raw[..2]);
            assert_eq!(printed_bytes(ep, c"empty".as_ptr()), b"");
            assert!(
                event_payload_print(ep, c"absent".as_ptr()).is_none(),
                "a missing item must stay distinguishable from one that prints as nothing"
            );
            assert_eq!(
                printed_bytes(ep, c"middle".as_ptr()),
                time_t::MIN
                    .to_string()
                    .as_bytes()
            );
            assert_eq!(
                printed_bytes(ep, c"a".as_ptr()),
                c_int::MIN
                    .to_string()
                    .as_bytes()
            );
            assert_eq!(
                printed_bytes(ep, c"z".as_ptr()),
                u_int::MAX
                    .to_string()
                    .as_bytes()
            );
            assert_eq!(printed_bytes(ep, c"pointer".as_ptr()), b"0x1234");
            assert_eq!(printed_bytes(ep, c"null".as_ptr()), b"(nil)");

            let names: Vec<CString> = visited(ep)
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            assert_eq!(
                names,
                [
                    c"a".to_owned(),
                    c"empty".to_owned(),
                    c"middle".to_owned(),
                    c"null".to_owned(),
                    c"pointer".to_owned(),
                    c"raw".to_owned(),
                    c"z".to_owned(),
                ]
            );

            let mut expected_log = Vec::new();
            expected_log.extend_from_slice(b"a=");
            expected_log.extend_from_slice(
                c_int::MIN
                    .to_string()
                    .as_bytes(),
            );
            expected_log.extend_from_slice(b", empty=, middle=");
            expected_log.extend_from_slice(
                time_t::MIN
                    .to_string()
                    .as_bytes(),
            );
            expected_log.extend_from_slice(b", null=(nil), pointer=0x1234, raw=");
            expected_log.extend_from_slice(&raw[..2]);
            expected_log.extend_from_slice(b", z=");
            expected_log.extend_from_slice(
                u_int::MAX
                    .to_string()
                    .as_bytes(),
            );
            assert_eq!(payload_log_bytes(ep), expected_log);

            event_payload_free(ep);
        }
    }

    /// The names a payload sorts by are raw bytes, which `strcmp` ordered as
    /// unsigned. A name is also kept whole: an item is found by every byte of it,
    /// not by a prefix.
    #[test]
    fn payload_orders_and_finds_names_by_raw_unsigned_bytes() {
        unsafe {
            let ep = event_payload_create();

            for (index, name) in [c"\x7f", c"\xff", c"\x01", c"name", c"name_long"]
                .into_iter()
                .enumerate()
            {
                event_payload_set_int(ep, name.as_ptr(), index as c_int);
            }

            let names: Vec<CString> = visited(ep)
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            assert_eq!(
                names,
                [
                    c"\x01".to_owned(),
                    c"name".to_owned(),
                    c"name_long".to_owned(),
                    c"\x7f".to_owned(),
                    c"\xff".to_owned(),
                ],
                "names were not ordered as unsigned bytes"
            );

            let mut value: c_int = -1;
            assert_eq!(event_payload_get_int(ep, c"name".as_ptr(), &raw mut value), 0);
            assert_eq!(value, 3);
            assert_eq!(event_payload_get_int(ep, c"name_long".as_ptr(), &raw mut value), 0);
            assert_eq!(value, 4);
            assert_eq!(
                event_payload_get_int(ep, c"nam".as_ptr(), &raw mut value),
                -1,
                "a prefix of a name must not find that name"
            );

            event_payload_free(ep);
        }
    }

    /// A string value ends at its first NUL, which is where `xvasprintf`'s result
    /// ended. Everything that reads it back sees the same cut.
    #[test]
    fn payload_string_values_end_at_their_first_nul() {
        unsafe {
            let ep = event_payload_create();
            event_payload_set_string(ep, c"text".as_ptr(), |value| {
                value.bytes(b"kept\0dropped");
            });

            assert_eq!(CStr::from_ptr(event_payload_get_string(ep, c"text".as_ptr())).to_bytes(), b"kept",);
            assert_eq!(printed_bytes(ep, c"text".as_ptr()), b"kept");
            assert_eq!(payload_log_bytes(ep), b"text=kept");
            assert_eq!(visited(ep), [(c"text".to_owned(), b"kept".to_vec())]);

            event_payload_free(ep);
        }
    }

    /// Items whose name starts with `_` belong to the dispatcher, so a consumer
    /// walking the payload never sees them -- but naming one still finds it.
    #[test]
    fn payload_hides_internal_items_from_a_walk_but_not_from_a_lookup() {
        unsafe {
            let ep = event_payload_create();
            let owner = 0x2000_usize as *mut c_void;

            event_payload_set_pointer(ep, c"_cmdq_item".as_ptr(), owner, None);
            event_payload_set_int(ep, c"shown".as_ptr(), 7);

            assert_eq!(visited(ep), [(c"shown".to_owned(), b"7".to_vec())]);
            assert_eq!(event_payload_get_pointer(ep, c"_cmdq_item".as_ptr()), owner);

            event_payload_free(ep);
        }
    }

    static REPLACED_POINTER_FREES: AtomicUsize = AtomicUsize::new(0);

    fn count_replaced_pointer_free(_: *mut c_void) {
        REPLACED_POINTER_FREES.fetch_add(1, Ordering::Relaxed);
    }

    /// Replacing an item under a name it already has leaves one value behind and
    /// releases the one it displaced, once, for every variant that owns something.
    #[test]
    fn payload_replacement_keeps_one_value_and_releases_the_displaced_one() {
        unsafe {
            let ep = event_payload_create();
            let old_session = test_session(1, c"old-session", 5);
            let new_session = test_session(2, c"new-session", 5);
            let old_pane = test_pane(3, 5);
            let new_pane = test_pane(4, 5);
            let old_client = test_client(c"old-client", 5);
            let new_client = test_client(c"new-client", 5);

            event_payload_set_string(ep, c"value".as_ptr(), |value| value.bytes(b"first"));
            event_payload_set_session(ep, c"session".as_ptr(), old_session);
            event_payload_set_pane(ep, c"pane".as_ptr(), old_pane);
            event_payload_set_client(ep, c"client".as_ptr(), old_client);
            event_payload_set_pointer(
                ep,
                c"pointer".as_ptr(),
                0x10_usize as *mut c_void,
                Some(count_replaced_pointer_free),
            );

            // Replacing a string with a scalar also proves a name keeps whatever
            // variant was stored last, not the variant it was created with.
            event_payload_set_int(ep, c"value".as_ptr(), 9);
            event_payload_set_session(ep, c"session".as_ptr(), new_session);
            event_payload_set_pane(ep, c"pane".as_ptr(), new_pane);
            event_payload_set_client(ep, c"client".as_ptr(), new_client);
            event_payload_set_pointer(ep, c"pointer".as_ptr(), 0x20_usize as *mut c_void, None);

            assert_eq!(
                REPLACED_POINTER_FREES.load(Ordering::Relaxed),
                1,
                "the displaced pointer was not released exactly once"
            );
            assert!(event_payload_get_string(ep, c"value".as_ptr()).is_null());
            let mut number: c_int = 0;
            assert_eq!(event_payload_get_int(ep, c"value".as_ptr(), &raw mut number), 0);
            assert_eq!(number, 9);
            assert_eq!(event_payload_get_session(ep, c"session".as_ptr()), new_session);
            assert_eq!(event_payload_get_pane(ep, c"pane".as_ptr()), new_pane);
            assert_eq!(event_payload_get_client(ep, c"client".as_ptr()), new_client);
            assert_eq!(event_payload_get_pointer(ep, c"pointer".as_ptr()), 0x20_usize as *mut c_void);

            assert_eq!((*old_session).references, 5, "displaced session kept a reference");
            assert_eq!((*old_pane).references, 5, "displaced pane kept a reference");
            assert_eq!((*old_client).references, 5, "displaced client kept a reference");
            assert_eq!((*new_session).references, 6);
            assert_eq!((*new_pane).references, 6);
            assert_eq!((*new_client).references, 6);

            // The replaced payload still prints one item per name.
            assert_eq!(
                visited(ep),
                [
                    (c"client".to_owned(), b"new-client".to_vec()),
                    (c"pane".to_owned(), b"%4".to_vec()),
                    (c"pointer".to_owned(), b"0x20".to_vec()),
                    (c"session".to_owned(), b"$2".to_vec()),
                    (c"value".to_owned(), b"9".to_vec()),
                ]
            );

            event_payload_free(ep);
            assert_eq!(REPLACED_POINTER_FREES.load(Ordering::Relaxed), 1);
            assert_eq!((*new_session).references, 5);
            assert_eq!((*new_pane).references, 5);
            assert_eq!((*new_client).references, 5);
        }
    }

    static FREED_POINTER_FREES: AtomicUsize = AtomicUsize::new(0);

    fn count_freed_pointer_free(_: *mut c_void) {
        FREED_POINTER_FREES.fetch_add(1, Ordering::Relaxed);
    }

    /// Freeing a payload releases every reference it took, once each, and runs a
    /// pointer's callback once.
    #[test]
    fn freeing_a_payload_releases_every_reference_exactly_once() {
        unsafe {
            let ep = event_payload_create();
            let s = test_session(11, c"session", 4);
            let wp = test_pane(12, 4);
            let c = test_client(c"client", 4);

            event_payload_set_session(ep, c"session".as_ptr(), s);
            event_payload_set_pane(ep, c"pane".as_ptr(), wp);
            event_payload_set_client(ep, c"client".as_ptr(), c);
            event_payload_set_pointer(
                ep,
                c"pointer".as_ptr(),
                0x30_usize as *mut c_void,
                Some(count_freed_pointer_free),
            );
            assert_eq!(((*s).references, (*wp).references, (*c).references), (5, 5, 5));

            event_payload_free(ep);

            assert_eq!(((*s).references, (*wp).references, (*c).references), (4, 4, 4));
            assert_eq!(FREED_POINTER_FREES.load(Ordering::Relaxed), 1);
        }
    }

    mod allocation {
        //! Exit behaviour of the payload's own allocations when one is refused.
        //!
        //! The payload used to build itself out of `xcalloc`, `xstrdup` and
        //! `xvasprintf`, each of which ended the process under its own diagnostic
        //! rather than leaving a half-built payload behind. The native storage keeps
        //! that policy, and that is a process-level fact: every case re-runs this test
        //! binary as a child under the shared allocation interposer, which refuses
        //! exactly the one reservation under test once the setup before it has
        //! succeeded.
        //!
        //! Each case has its own child test rather than its own environment variable,
        //! so the parent never has to mutate its own environment to select one.

        use std::mem::size_of;
        use std::path::Path;
        use std::process::Output;

        use crate::app::log::{log_add_level, log_open};
        use crate::platform::alloc_failure_harness::{
            arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
        };

        use super::super::*;

        /// Bytes a refused string value carries. The length is odd and unusual so no
        /// unrelated allocation in the child matches the message reservation.
        const MESSAGE_SIZE: usize = 6173;

        /// Length of the name a refused `xstrdup` is asked to copy, chosen for the same
        /// reason.
        const NAME_SIZE: usize = 4093;

        const CHILD_ENV: &str = "SOMA_EVENT_PAYLOAD_ALLOC_FAILURE_CHILD";
        const LOG_PREFIX: &str = "tmux-event-payload-allocation-";
        const PROCEEDED: &str = "proceeded";

        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Site {
            /// The payload itself, the old `xcalloc(1, sizeof(struct event_payload))`.
            Payload,
            /// The vector that takes a new item, the old per-item `xcalloc`.
            Item,
            /// The payload's own copy of an item name, the old `xstrdup`.
            Name,
            /// A string value, the old `xvasprintf`.
            Value,
            /// The NUL-terminated buffer that value is handed out as. That is a second
            /// reservation, not the one the writer assembled.
            ValueNul,
        }

        const SITES: [Site; 5] = [Site::Payload, Site::Item, Site::Name, Site::Value, Site::ValueNul];

        impl Site {
            fn case(self) -> &'static str {
                match self {
                    Self::Payload => "payload",
                    Self::Item => "item",
                    Self::Name => "name",
                    Self::Value => "value",
                    Self::ValueNul => "value-nul",
                }
            }

            fn child_test(self) -> &'static str {
                match self {
                    Self::Payload => "events::payload::tests::allocation::payload_child",
                    Self::Item => "events::payload::tests::allocation::item_child",
                    Self::Name => "events::payload::tests::allocation::name_child",
                    Self::Value => "events::payload::tests::allocation::value_child",
                    Self::ValueNul => "events::payload::tests::allocation::value_nul_child",
                }
            }

            /// Byte count the interposer refuses, which is the real reservation rather
            /// than the size the diagnostic quotes.
            fn fail_size(self) -> usize {
                match self {
                    Self::Payload => size_of::<event_payload>(),
                    Self::Item => item_reserve_malloc_size(),
                    Self::Name => NAME_SIZE + 1,
                    Self::Value => MESSAGE_SIZE,
                    Self::ValueNul => MESSAGE_SIZE + 1,
                }
            }

            /// Text the refused reservation is fatal under, kept from the allocator C
            /// used at that step.
            fn expected_fatal(self) -> String {
                match self {
                    Self::Payload => format!(
                        "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                        size_of::<event_payload>()
                    ),
                    Self::Item => format!(
                        "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                        size_of::<PayloadItem>()
                    ),
                    Self::Name => "fatal: Cannot allocate memory: xstrdup".to_owned(),
                    Self::Value | Self::ValueNul => "fatal: Cannot allocate memory: xvasprintf".to_owned(),
                }
            }
        }

        /// Bytes the allocator sees when an empty item vector takes its first item. A
        /// vector reserves a whole capacity, not the one element the diagnostic
        /// reports.
        fn item_reserve_malloc_size() -> usize {
            let mut probe = Vec::<PayloadItem>::new();
            probe
                .try_reserve(1)
                .expect("probe reserve for an empty payload");
            probe
                .capacity()
                .checked_mul(size_of::<PayloadItem>())
                .expect("item reserve size overflow")
        }

        #[test]
        fn payload_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Payload);
        }

        #[test]
        fn item_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Item);
        }

        #[test]
        fn item_name_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Name);
        }

        #[test]
        fn string_value_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::Value);
        }

        #[test]
        fn string_value_nul_buffer_allocation_failure_exits_like_fatal() {
            prove_fatal(Site::ValueNul);
        }

        /// Negative control: the same children and the same payloads with only the
        /// interposer removed. Each path then finishes and records it, so the fatal
        /// exits above are attributable to the injected failure rather than to the
        /// payload or the child harness.
        #[test]
        fn payload_allocation_paths_proceed_without_the_injected_failure() {
            for site in SITES {
                let run_root = new_run_root(&format!("event-payload-control-{}", site.case()));

                let output = spawn(&run_root, site, None);
                let log = child_log(&run_root, LOG_PREFIX);

                assert_eq!(
                    output
                        .status
                        .code(),
                    Some(0),
                    "{} control child did not finish normally: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                    site.case(),
                    output.status,
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr),
                );
                assert!(
                    !log.contains("fatal:"),
                    "{} control child reported a fatal without an injected failure:\n{log}",
                    site.case(),
                );
                assert!(
                    run_root
                        .join(PROCEEDED)
                        .is_file(),
                    "{} control child never reached the end of the production path",
                    site.case(),
                );

                std::fs::remove_dir_all(&run_root).expect("failed to clean the payload control directory");
            }
        }

        fn prove_fatal(site: Site) {
            let run_root = new_run_root(&format!("event-payload-{}", site.case()));
            let preload = compile_interposer(&run_root);

            let output = spawn(&run_root, site, Some(&preload));
            let log = child_log(&run_root, LOG_PREFIX);

            assert_eq!(
                output
                    .status
                    .code(),
                Some(1),
                "{} refused allocation did not exit like fatal: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                site.case(),
                output.status,
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert!(
                !stderr.contains("memory allocation of"),
                "{} aborted in the allocator instead of exiting like fatal:\n{stderr}",
                site.case(),
            );
            assert_timestamped_fatal(&log, &site.expected_fatal());
            assert!(
                !run_root
                    .join(PROCEEDED)
                    .exists(),
                "{} recorded progress after a refused allocation",
                site.case(),
            );

            std::fs::remove_dir_all(&run_root).expect("failed to clean the payload failure directory");
        }

        fn spawn(run_root: &Path, site: Site, preload: Option<&Path>) -> Output {
            run_child(run_root, CHILD_ENV, site.child_test(), site.fail_size(), preload)
        }

        /// Runs one case's production path in the child, arming the interposer only
        /// once everything the case does not test already exists.
        fn run_site(site: Site) {
            if std::env::var_os(CHILD_ENV).is_none() {
                return;
            }
            unsafe {
                log_add_level();
                log_open(c"event-payload-allocation".as_ptr());
            }

            // Both payloads are built with spare capacity, before arming, so neither
            // their own buffers nor their lengths can be confused with the reservation
            // under test.
            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');
            let mut name = Vec::with_capacity(2 * NAME_SIZE);
            name.resize(NAME_SIZE, b'n');
            let name = std::ffi::CString::new(name).expect("the long name has no NUL");

            unsafe {
                if site == Site::Payload {
                    arm_interposer();
                }
                let ep = event_payload_create();

                match site {
                    Site::Payload => {}
                    Site::Item => {
                        arm_interposer();
                        event_payload_set_int(ep, c"item".as_ptr(), 1);
                    }
                    Site::Name => {
                        arm_interposer();
                        event_payload_set_int(ep, name.as_ptr(), 1);
                    }
                    Site::Value | Site::ValueNul => {
                        arm_interposer();
                        event_payload_set_string(ep, c"value".as_ptr(), |value| value.bytes(&text));
                    }
                }

                std::fs::write(PROCEEDED, b"1").expect("failed to record payload allocation progress");
                event_payload_free(ep);
            }
        }

        #[test]
        fn payload_child() {
            run_site(Site::Payload);
        }

        #[test]
        fn item_child() {
            run_site(Site::Item);
        }

        #[test]
        fn name_child() {
            run_site(Site::Name);
        }

        #[test]
        fn value_child() {
            run_site(Site::Value);
        }

        #[test]
        fn value_nul_child() {
            run_site(Site::ValueNul);
        }
    }
}
