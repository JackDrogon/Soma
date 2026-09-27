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
use bstr::{BStr, BString, ByteSlice};
use core::ffi::{c_char, c_void};
use std::ffi::{CStr, CString};
use std::{mem, ptr};

use super::{events_out_of_memory, events_own_c_bytes, hooks::event_c_bytes};

pub use crate::format::format_tree;
pub use crate::mux::session::session;
use crate::mux::session::{session_add_ref, session_alive, session_remove_ref};
pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_add_ref, window_has_pane, window_pane_add_ref, window_pane_remove_ref, window_remove_ref,
    winlink_find_by_index,
};

pub use crate::platform::libc_bindings::NULL;

/// The `from` strings the reference counters log. They name the payload step
/// that took or released the reference, so a leak is attributable.
const SET_TARGET: &CStr = c"event_payload_set_target";
const FREE_TARGET: &CStr = c"event_payload_free_target";
const SET_SESSION: &CStr = c"event_payload_set_session";
const SET_WINDOW: &CStr = c"event_payload_set_window";
const SET_PANE: &CStr = c"event_payload_set_pane";
const FREE_VALUE: &CStr = c"event_payload_free_value";

macro_rules! retain_payload_object {
    ($call:expr) => {
        unsafe { $call }
    };
}

// Legacy payload adapters already require their key pointer to be a valid C string.
macro_rules! payload_key {
    ($name:expr) => {
        event_c_bytes!($name)
    };
}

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

impl event_payload {
    /// Stores C-string bytes under `key`; both end at their first NUL.
    pub(crate) fn set(&mut self, key: &[u8], value: impl AsRef<[u8]>) {
        let value = value.as_ref();
        let value = build_c_string_or_fatal(|out| out.bytes(value));
        payload_set(self, key, PayloadValue::String(value));
    }

    /// Borrows the string stored under `key`.
    pub(crate) fn get(&self, key: &[u8]) -> Option<&BStr> {
        match payload_find(self, key) {
            Some(PayloadValue::String(value)) => Some(
                value
                    .as_bytes()
                    .as_bstr(),
            ),
            _ => None,
        }
    }

    pub(crate) fn set_time(&mut self, key: &[u8], value: i64) {
        payload_set(self, key, PayloadValue::Time(value));
    }

    pub(crate) fn time(&self, key: &[u8]) -> Option<i64> {
        match payload_find(self, key) {
            Some(PayloadValue::Time(value)) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn set_int(&mut self, key: &[u8], value: i32) {
        payload_set(self, key, PayloadValue::Int(value));
    }

    pub(crate) fn int(&self, key: &[u8]) -> Option<i32> {
        match payload_find(self, key) {
            Some(PayloadValue::Int(value)) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn set_uint(&mut self, key: &[u8], value: u32) {
        payload_set(self, key, PayloadValue::Uint(value));
    }

    pub(crate) fn uint(&self, key: &[u8]) -> Option<u32> {
        match payload_find(self, key) {
            Some(PayloadValue::Uint(value)) => Some(*value),
            _ => None,
        }
    }

    /// Retains `client` and stores it under `key`.
    pub(crate) fn set_client(&mut self, key: &[u8], client: &mut client) {
        client.references += 1;
        payload_set(self, key, PayloadValue::Client(ptr::from_mut(client)));
    }

    pub(crate) fn client(&self, key: &[u8]) -> Option<*mut client> {
        match payload_find(self, key) {
            Some(PayloadValue::Client(client)) => Some(*client),
            _ => None,
        }
    }

    /// Retains `session` and stores it under `key`.
    pub(crate) fn set_session(&mut self, key: &[u8], session: &session) {
        let session = ptr::from_ref(session).cast_mut();
        retain_payload_object!(session_add_ref(session, SET_SESSION.as_ptr()));
        payload_set(self, key, PayloadValue::Session(session));
    }

    pub(crate) fn session(&self, key: &[u8]) -> Option<*mut session> {
        match payload_find(self, key) {
            Some(PayloadValue::Session(session)) => Some(*session),
            _ => None,
        }
    }

    /// Retains `window` and stores it under `key`.
    pub(crate) fn set_window(&mut self, key: &[u8], window: &window) {
        let window = ptr::from_ref(window).cast_mut();
        retain_payload_object!(window_add_ref(window, SET_WINDOW.as_ptr()));
        payload_set(self, key, PayloadValue::Window(window));
    }

    pub(crate) fn window(&self, key: &[u8]) -> Option<*mut window> {
        match payload_find(self, key) {
            Some(PayloadValue::Window(window)) => Some(*window),
            _ => None,
        }
    }

    /// Retains `pane` and stores it under `key`.
    pub(crate) fn set_pane(&mut self, key: &[u8], pane: &mut window_pane) {
        let pane = ptr::from_mut(pane);
        retain_payload_object!(window_pane_add_ref(pane, SET_PANE.as_ptr()));
        payload_set(self, key, PayloadValue::Pane(pane));
    }

    pub(crate) fn pane(&self, key: &[u8]) -> Option<*mut window_pane> {
        match payload_find(self, key) {
            Some(PayloadValue::Pane(pane)) => Some(*pane),
            _ => None,
        }
    }

    pub(crate) fn set_pointer<T>(&mut self, key: &[u8], pointer: *mut T, release: Option<Box<dyn FnOnce()>>) {
        payload_set(
            self,
            key,
            PayloadValue::Pointer {
                ptr: pointer.cast(),
                release,
            },
        );
    }

    pub(crate) fn pointer<T>(&self, key: &[u8]) -> Option<*mut T> {
        match payload_find(self, key) {
            Some(PayloadValue::Pointer {
                ptr,
                ..
            }) => Some(ptr.cast()),
            _ => None,
        }
    }

    /// Returns the bytes this value prints as.
    pub(crate) fn printed(&self, key: &[u8]) -> Option<BString> {
        let value = payload_find(self, key)?;
        Some(payload_value_bytes(value).into())
    }

    /// Visits public items in bytewise key order.
    pub(crate) fn visit_public(&self, mut visit: impl FnMut(&BStr, &[u8])) {
        for item in &self.items {
            if !item.is_public() {
                continue;
            }
            let printed = payload_value_bytes(&item.value);
            visit(
                item.name
                    .as_bytes()
                    .as_bstr(),
                c_string_bytes(&printed),
            );
        }
    }

    /// Publishes public items under one byte prefix.
    pub(crate) unsafe fn add_formats(&self, tree: *mut format_tree, prefix: &[u8]) {
        payload_add_formats(self, tree, c_string_bytes(prefix));
    }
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
    Time(i64),
    Int(i32),
    Uint(u32),
    Client(*mut client),
    Session(*mut session),
    Window(*mut window),
    Pane(*mut window_pane),
    Pointer {
        ptr: *mut c_void,
        release: Option<Box<dyn FnOnce()>>,
    },
}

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
                release,
                ..
            } => {
                if let Some(release) = release.take() {
                    release();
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
    let payload = Box::try_new(event_payload {
        items: Vec::new(),
        target: cmd_find_state::default(),
    })
    .unwrap_or_else(|_| events_out_of_memory(size_of::<event_payload>()));
    let payload = Box::into_raw(payload);
    cmd_find_clear_state(&mut (*payload).target, FindFlags::empty());
    payload
}

pub(crate) unsafe fn event_payload_free(ep: *mut event_payload) {
    let mut payload = Box::from_raw(ep);
    // Items release their references in name order, as the tree walk did,
    // before the target releases its own.
    payload
        .items
        .clear();
    payload_free_target(&mut payload.target);
}

unsafe fn payload_free_target(target: &mut cmd_find_state) {
    let session = target.session();
    if !session.is_null() {
        session_remove_ref(session, FREE_TARGET.as_ptr());
    }
    let window = target.window();
    if !window.is_null() {
        window_remove_ref(window, FREE_TARGET.as_ptr());
    }
    let pane = target.pane();
    if !pane.is_null() {
        window_pane_remove_ref(pane, FREE_TARGET.as_ptr());
    }
    cmd_find_clear_state(target, FindFlags::empty());
}

pub(crate) unsafe fn event_payload_set_target(ep: *mut event_payload, state: &cmd_find_state) {
    // SAFETY: the payload owns its target and `state` is never that target.
    let target = &mut (*ep).target;
    payload_free_target(target);
    let session = state.session();
    // Taking references changes the session, window and pane counts, never the winlink.
    let winlink = state
        .winlink()
        .as_ref();
    let window = state.window();
    let pane = state.pane();
    if !session.is_null() {
        session_add_ref(session, SET_TARGET.as_ptr());
        target.set_session(session.as_ref());
    }
    if let Some(winlink) = winlink {
        target.index = winlink.idx;
        if target
            .session()
            .is_null()
        {
            let link_session = winlink.session();
            session_add_ref(link_session, SET_TARGET.as_ptr());
            target.set_session(link_session.as_ref());
        }
    } else {
        target.index = -1;
    }
    if !window.is_null() {
        window_add_ref(window, SET_TARGET.as_ptr());
        target.set_window(window.as_ref());
    } else if let Some(winlink) = winlink {
        let link_window = winlink.window();
        window_add_ref(link_window, SET_TARGET.as_ptr());
        target.set_window(link_window.as_ref());
    }
    if !pane.is_null() {
        window_pane_add_ref(pane, SET_TARGET.as_ptr());
        target.set_pane(pane.as_ref());
    }
}

pub(crate) unsafe fn event_payload_get_target(ep: *mut event_payload, state: &mut cmd_find_state) -> i32 {
    // SAFETY: the payload owns its target and `state` is never that target.
    let stored = &(*ep).target;
    let session = stored.session();
    let window = stored.window();
    let pane = stored.pane();
    let mut winlink: *mut winlink = ptr::null_mut();
    let flags = state.flags;
    if stored.index != -1 && !session.is_null() && !window.is_null() && session_alive(session) != 0 {
        winlink = winlink_find_by_index(&raw mut (*session).windows, stored.index);
        if let Some(found) = winlink.as_ref()
            && found.window() != window
        {
            winlink = ptr::null_mut();
        }
    }
    cmd_find_clear_state(state, flags);
    state.set_session(session.as_ref());
    state.set_window(window.as_ref());
    state.set_pane(pane.as_ref());
    state.set_winlink(winlink.as_ref());
    state.index = if !winlink.is_null() { (*winlink).idx } else { -1 };
    if cmd_find_valid_state(state) != 0 {
        return 1;
    }
    if let Some(link) = winlink.as_ref()
        && !pane.is_null()
        && window_has_pane(link.window(), pane) != 0
    {
        cmd_find_from_winlink_pane(state, winlink, pane, flags);
        if cmd_find_valid_state(state) != 0 {
            return 1;
        }
    }
    if !pane.is_null() && cmd_find_from_pane(state, pane, flags) == 0 && cmd_find_valid_state(state) != 0 {
        return 1;
    }
    if !winlink.is_null() {
        cmd_find_from_winlink(state, winlink, flags);
        if cmd_find_valid_state(state) != 0 {
            return 1;
        }
    }
    if !session.is_null()
        && !window.is_null()
        && session_alive(session) != 0
        && cmd_find_from_session_window(state, session, window, flags) == 0
        && cmd_find_valid_state(state) != 0
    {
        return 1;
    }
    if !session.is_null() && session_alive(session) != 0 {
        cmd_find_from_session(state, session, flags);
        if cmd_find_valid_state(state) != 0 {
            return 1;
        }
    }
    if cmd_find_from_nothing(state, flags) == 0 {
        return 1;
    }
    cmd_find_clear_state(state, flags);
    0
}

/// Stores `value` under `name`, replacing whatever was there.
fn payload_set(payload: &mut event_payload, name: &[u8], value: PayloadValue) {
    let name = events_own_c_bytes(name);

    // Step 1: install the new value and take the replaced one out of the
    // payload.
    let replaced = payload_install(payload, name, value);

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
        Ok(slot) => Some(mem::replace(&mut payload.items[slot].value, value)),
        Err(slot) => {
            payload
                .items
                .try_reserve(1)
                .unwrap_or_else(|_| events_out_of_memory(size_of::<PayloadItem>()));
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
fn payload_find<'a>(payload: &'a event_payload, name: &[u8]) -> Option<&'a PayloadValue> {
    let name = c_string_bytes(name);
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
    let value = payload_build_bytes(build);
    (*ep).set(payload_key!(name), value);
}

pub(crate) unsafe fn event_payload_set_time(ep: *mut event_payload, name: *const c_char, value: i64) {
    (*ep).set_time(payload_key!(name), value);
}

pub(crate) unsafe fn event_payload_set_int(ep: *mut event_payload, name: *const c_char, value: i32) {
    (*ep).set_int(payload_key!(name), value);
}

pub(crate) unsafe fn event_payload_set_uint(ep: *mut event_payload, name: *const c_char, value: u32) {
    (*ep).set_uint(payload_key!(name), value);
}

pub(crate) unsafe fn event_payload_set_client(ep: *mut event_payload, name: *const c_char, c: *mut client) {
    (*ep).set_client(payload_key!(name), &mut *c);
}

pub(crate) unsafe fn event_payload_set_session(ep: *mut event_payload, name: *const c_char, s: *mut session) {
    (*ep).set_session(payload_key!(name), &*s);
}

pub(crate) unsafe fn event_payload_set_window(ep: *mut event_payload, name: *const c_char, w: *mut window) {
    (*ep).set_window(payload_key!(name), &*w);
}

pub(crate) unsafe fn event_payload_set_pane(ep: *mut event_payload, name: *const c_char, wp: *mut window_pane) {
    (*ep).set_pane(payload_key!(name), &mut *wp);
}

pub(crate) unsafe fn event_payload_set_pointer(
    ep: *mut event_payload,
    name: *const c_char,
    ptr: *mut c_void,
    release: Option<Box<dyn FnOnce()>>,
) {
    (*ep).set_pointer(payload_key!(name), ptr, release);
}

/// The stored string, valid for as long as the payload keeps this item.
pub(crate) unsafe fn event_payload_get_string(ep: *mut event_payload, name: *const c_char) -> *const c_char {
    match (*ep).get(payload_key!(name)) {
        Some(value) => value
            .as_ptr()
            .cast(),
        None => ptr::null(),
    }
}

pub(crate) unsafe fn event_payload_get_time(ep: *mut event_payload, name: *const c_char) -> i64 {
    (*ep)
        .time(payload_key!(name))
        .unwrap_or(0)
}

pub(crate) unsafe fn event_payload_get_int(ep: *mut event_payload, name: *const c_char, value: *mut i32) -> i32 {
    match (*ep).int(payload_key!(name)) {
        Some(number) => {
            *value = number;
            0 as i32
        }
        _ => -1 as i32,
    }
}

pub(crate) unsafe fn event_payload_get_uint(
    ep: *mut event_payload,
    name: *const c_char,
    value: *mut u32,
) -> i32 {
    match (*ep).uint(payload_key!(name)) {
        Some(number) => {
            *value = number;
            0 as i32
        }
        _ => -1 as i32,
    }
}

pub(crate) unsafe fn event_payload_get_client(ep: *mut event_payload, name: *const c_char) -> *mut client {
    (*ep)
        .client(payload_key!(name))
        .unwrap_or(ptr::null_mut())
}

pub(crate) unsafe fn event_payload_get_session(ep: *mut event_payload, name: *const c_char) -> *mut session {
    (*ep)
        .session(payload_key!(name))
        .unwrap_or(ptr::null_mut())
}

pub(crate) unsafe fn event_payload_get_window(ep: *mut event_payload, name: *const c_char) -> *mut window {
    (*ep)
        .window(payload_key!(name))
        .unwrap_or(ptr::null_mut())
}

pub(crate) unsafe fn event_payload_get_pane(ep: *mut event_payload, name: *const c_char) -> *mut window_pane {
    (*ep)
        .pane(payload_key!(name))
        .unwrap_or(ptr::null_mut())
}

pub(crate) unsafe fn event_payload_get_pointer(ep: *mut event_payload, name: *const c_char) -> *mut c_void {
    (*ep)
        .pointer(payload_key!(name))
        .unwrap_or(NULL)
}

/// Appends the bytes this value prints as.
fn payload_append_value(out: &mut ByteWriter, value: &PayloadValue) {
    unsafe {
        match value {
            PayloadValue::String(text) => out.bytes(text.as_bytes()),
            PayloadValue::Time(time) => write!(out, "{time}"),
            PayloadValue::Int(number) => write!(out, "{number}"),
            PayloadValue::Uint(number) => write!(out, "{number}"),
            PayloadValue::Client(c) => out.bytes(event_c_bytes!((**c).name)),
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
}

fn payload_append_pointer(out: &mut ByteWriter, pointer: *mut c_void) {
    if pointer.is_null() {
        out.bytes(b"(nil)");
    } else {
        write!(out, "{pointer:p}");
    }
}

fn payload_value_bytes(value: &PayloadValue) -> Vec<u8> {
    payload_build_bytes(|out| payload_append_value(out, value))
}

/// The printed value as a string the caller owns, or `None` when the payload
/// has no item under that name.
///
/// A missing item and an item that prints as nothing stay distinguishable, as
/// they were when this returned `NULL` against `xmemdup("")`. The value ends at
/// its first NUL, which is where the `char *` this replaces ended.
pub(crate) unsafe fn event_payload_print(ep: *mut event_payload, name: *const c_char) -> Option<CString> {
    let value = payload_find(&*ep, payload_key!(name))?;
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
        payload_key!(prefix)
    };
    (*ep).add_formats(ft, prefix);
}

unsafe fn payload_add_formats(payload: &event_payload, ft: *mut format_tree, prefix: &[u8]) {
    // SAFETY: the caller owns the format tree for the duration of this publication.
    let tree = &mut *ft;
    for item in &payload.items {
        if !item.is_public() {
            continue;
        }
        let key = item
            .name
            .as_bytes();
        let name = payload_build_bytes(|out| {
            out.bytes(prefix);
            out.bytes(key);
        });
        let value = payload_value_bytes(&item.value);
        tree.add_owned(&name, value.into());

        // A session or window is published by id, which does not carry the
        // name a user typed, so that goes beside it.
        let object_name = match &item.value {
            PayloadValue::Session(s) => (**s)
                .name
                .as_ptr(),
            PayloadValue::Window(w) => (**w).name,
            _ => continue,
        };
        let name = payload_build_bytes(|out| {
            out.bytes(prefix);
            out.bytes(key);
            out.bytes(b"_name");
        });
        let object_name = event_c_bytes!(object_name);
        tree.add(&name, |message| message.bytes(object_name));
    }
}

fn payload_log_bytes(payload: &event_payload) -> Vec<u8> {
    payload_build_bytes(|out| {
        for (index, item) in payload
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
    let bytes = payload_log_bytes(&*ep);
    log_debug(
        c"%s%.*s".as_ptr(),
        prefix.as_ptr(),
        bytes.len() as i32,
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

    use std::ffi::CStr;
    use std::mem::{ManuallyDrop, MaybeUninit};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::mux::{PaneId, SessionId};

    use super::*;

    /// Objects the payload paths can read without constructing the rest of one.
    /// Only the fields those paths touch are written, and the box is leaked so Drop
    /// never runs on the uninitialised remainder.
    fn test_session(id: u32, name: &'static CStr, references: i32) -> *mut session {
        let mut storage = Box::new(MaybeUninit::<session>::uninit());
        let s = storage
            .as_mut_ptr()
            .cast::<session>();
        unsafe {
            (&raw mut (*s).id).write(SessionId::new(id));
            (&raw mut (*s).name).write(name.to_owned());
            crate::mux::session::session_test_initialize_references(s, references);
        }
        let _ = ManuallyDrop::new(storage);
        s
    }

    fn test_pane(id: u32, references: i32) -> *mut window_pane {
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

    fn test_client(name: &'static CStr, references: i32) -> *mut client {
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
    fn printed_bytes(payload: &event_payload, name: &[u8]) -> Vec<u8> {
        payload
            .printed(name)
            .expect("the payload has an item under this name")
            .to_vec()
    }

    fn visited(payload: &event_payload) -> Vec<(BString, Vec<u8>)> {
        let mut items = Vec::new();
        payload.visit_public(|name, value| {
            items.push((name.to_owned(), value.to_vec()));
        });
        items
    }

    #[test]
    fn payload_printing_preserves_raw_empty_scalar_and_key_order_bytes() {
        unsafe {
            let ep = event_payload_create();
            let raw = [0xff_u8, b'=', 0];
            let payload = &mut *ep;

            payload.set_uint(b"z", u32::MAX);
            payload.set(b"raw", raw);
            payload.set_time(b"middle", i64::MIN);
            payload.set(b"empty", b"");
            payload.set_int(b"a", i32::MIN);
            payload.set_pointer(b"pointer", 0x1234_usize as *mut c_void, None);
            payload.set_pointer(b"null", NULL, None);

            assert_eq!(payload.get(b"raw"), Some(raw[..2].as_bstr()));
            assert_eq!(payload.get(b"empty"), Some(b"".as_bstr()));
            assert_eq!(payload.get(b"absent"), None);
            assert_eq!(payload.time(b"middle"), Some(i64::MIN));
            assert_eq!(payload.int(b"a"), Some(i32::MIN));
            assert_eq!(payload.uint(b"z"), Some(u32::MAX));
            assert_eq!(payload.pointer(b"pointer"), Some(0x1234_usize as *mut c_void));
            assert_eq!(payload.pointer::<c_void>(b"absent"), None);
            assert_eq!(printed_bytes(payload, b"raw"), &raw[..2]);
            assert_eq!(
                payload
                    .printed(b"raw")
                    .as_ref()
                    .map(|value| value
                        .as_slice()
                        .as_bstr()),
                Some(raw[..2].as_bstr())
            );
            assert_eq!(printed_bytes(payload, b"empty"), b"");
            assert!(
                payload
                    .printed(b"absent")
                    .is_none(),
                "a missing item must stay distinguishable from one that prints as nothing"
            );
            assert_eq!(
                printed_bytes(payload, b"middle"),
                i64::MIN
                    .to_string()
                    .as_bytes()
            );
            assert_eq!(
                printed_bytes(payload, b"a"),
                i32::MIN
                    .to_string()
                    .as_bytes()
            );
            assert_eq!(
                printed_bytes(payload, b"z"),
                u32::MAX
                    .to_string()
                    .as_bytes()
            );
            assert_eq!(printed_bytes(payload, b"pointer"), b"0x1234");
            assert_eq!(printed_bytes(payload, b"null"), b"(nil)");

            let names: Vec<BString> = visited(payload)
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            assert_eq!(
                names,
                [
                    BString::from(b"a"),
                    BString::from(b"empty"),
                    BString::from(b"middle"),
                    BString::from(b"null"),
                    BString::from(b"pointer"),
                    BString::from(b"raw"),
                    BString::from(b"z"),
                ]
            );
            let mut byte_names = Vec::new();
            payload.visit_public(|name, _| byte_names.push(name.to_owned()));
            assert_eq!(
                byte_names,
                [
                    b"a".as_slice(),
                    b"empty".as_slice(),
                    b"middle".as_slice(),
                    b"null".as_slice(),
                    b"pointer".as_slice(),
                    b"raw".as_slice(),
                    b"z".as_slice(),
                ]
                .map(BString::from)
            );

            let mut expected_log = Vec::new();
            expected_log.extend_from_slice(b"a=");
            expected_log.extend_from_slice(
                i32::MIN
                    .to_string()
                    .as_bytes(),
            );
            expected_log.extend_from_slice(b", empty=, middle=");
            expected_log.extend_from_slice(
                i64::MIN
                    .to_string()
                    .as_bytes(),
            );
            expected_log.extend_from_slice(b", null=(nil), pointer=0x1234, raw=");
            expected_log.extend_from_slice(&raw[..2]);
            expected_log.extend_from_slice(b", z=");
            expected_log.extend_from_slice(
                u32::MAX
                    .to_string()
                    .as_bytes(),
            );
            assert_eq!(payload_log_bytes(&*ep), expected_log);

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
            let payload = &mut *ep;

            for (index, name) in (0_i32..).zip([c"\x7f", c"\xff", c"\x01", c"name", c"name_long"]) {
                payload.set_int(name.to_bytes(), index);
            }

            let names: Vec<BString> = visited(payload)
                .into_iter()
                .map(|(name, _)| name)
                .collect();
            assert_eq!(
                names,
                [
                    BString::from(b"\x01"),
                    BString::from(b"name"),
                    BString::from(b"name_long"),
                    BString::from(b"\x7f"),
                    BString::from(b"\xff"),
                ],
                "names were not ordered as unsigned bytes"
            );

            assert_eq!(payload.int(b"name"), Some(3));
            assert_eq!(payload.int(b"name_long"), Some(4));
            assert_eq!(payload.int(b"nam"), None, "a prefix of a name must not find that name");

            event_payload_free(ep);
        }
    }

    /// A string value ends at its first NUL, which is where `xvasprintf`'s result
    /// ended. Everything that reads it back sees the same cut.
    #[test]
    fn payload_string_values_end_at_their_first_nul() {
        unsafe {
            let ep = event_payload_create();
            let payload = &mut *ep;
            payload.set(b"text\0ignored", b"kept\0dropped");

            assert_eq!(payload.get(b"text"), Some(b"kept".as_bstr()));
            assert_eq!(payload.get(b"text\0another"), Some(b"kept".as_bstr()));
            assert_eq!(printed_bytes(payload, b"text"), b"kept");
            assert_eq!(payload_log_bytes(&*ep), b"text=kept");
            assert_eq!(visited(payload), [(BString::from(b"text"), b"kept".to_vec())]);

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
            let payload = &mut *ep;

            payload.set_pointer(b"_cmdq_item", owner, None);
            payload.set_int(b"shown", 7);

            assert_eq!(visited(payload), [(BString::from(b"shown"), b"7".to_vec())]);
            assert_eq!(payload.pointer(b"_cmdq_item"), Some(owner));

            event_payload_free(ep);
        }
    }

    static REPLACED_POINTER_FREES: AtomicUsize = AtomicUsize::new(0);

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
            let payload = &mut *ep;

            payload.set(b"value", b"first");
            payload.set_session(b"session", &*old_session);
            payload.set_pane(b"pane", &mut *old_pane);
            payload.set_client(b"client", &mut *old_client);
            payload.set_pointer(
                b"pointer",
                0x10_usize as *mut c_void,
                Some(Box::new(|| {
                    REPLACED_POINTER_FREES.fetch_add(1, Ordering::Relaxed);
                })),
            );

            // Replacing a string with a scalar also proves a name keeps whatever
            // variant was stored last, not the variant it was created with.
            payload.set_int(b"value", 9);
            payload.set_session(b"session", &*new_session);
            payload.set_pane(b"pane", &mut *new_pane);
            payload.set_client(b"client", &mut *new_client);
            payload.set_pointer(b"pointer", 0x20_usize as *mut c_void, None);

            assert_eq!(
                REPLACED_POINTER_FREES.load(Ordering::Relaxed),
                1,
                "the displaced pointer was not released exactly once"
            );
            assert_eq!(payload.get(b"value"), None);
            assert_eq!(payload.int(b"value"), Some(9));
            assert_eq!(payload.session(b"session"), Some(new_session));
            assert_eq!(payload.pane(b"pane"), Some(new_pane));
            assert_eq!(payload.client(b"client"), Some(new_client));
            assert_eq!(payload.pointer(b"pointer"), Some(0x20_usize as *mut c_void));

            assert_eq!(
                crate::mux::session::session_test_reference_count(old_session),
                5,
                "displaced session kept a reference"
            );
            assert_eq!((*old_pane).references, 5, "displaced pane kept a reference");
            assert_eq!((*old_client).references, 5, "displaced client kept a reference");
            assert_eq!(crate::mux::session::session_test_reference_count(new_session), 6);
            assert_eq!((*new_pane).references, 6);
            assert_eq!((*new_client).references, 6);

            // The replaced payload still prints one item per name.
            assert_eq!(
                visited(payload),
                [
                    (BString::from(b"client"), b"new-client".to_vec()),
                    (BString::from(b"pane"), b"%4".to_vec()),
                    (BString::from(b"pointer"), b"0x20".to_vec()),
                    (BString::from(b"session"), b"$2".to_vec()),
                    (BString::from(b"value"), b"9".to_vec()),
                ]
            );

            event_payload_free(ep);
            assert_eq!(REPLACED_POINTER_FREES.load(Ordering::Relaxed), 1);
            assert_eq!(crate::mux::session::session_test_reference_count(new_session), 5);
            assert_eq!((*new_pane).references, 5);
            assert_eq!((*new_client).references, 5);
        }
    }

    static FREED_POINTER_FREES: AtomicUsize = AtomicUsize::new(0);

    /// Freeing a payload releases every reference it took, once each, and runs a
    /// pointer's callback once.
    #[test]
    fn freeing_a_payload_releases_every_reference_exactly_once() {
        unsafe {
            let ep = event_payload_create();
            let s = test_session(11, c"session", 4);
            let wp = test_pane(12, 4);
            let c = test_client(c"client", 4);
            let payload = &mut *ep;

            payload.set_session(b"session", &*s);
            payload.set_pane(b"pane", &mut *wp);
            payload.set_client(b"client", &mut *c);
            payload.set_pointer(
                b"pointer",
                0x30_usize as *mut c_void,
                Some(Box::new(|| {
                    FREED_POINTER_FREES.fetch_add(1, Ordering::Relaxed);
                })),
            );
            assert_eq!(
                (crate::mux::session::session_test_reference_count(s), (*wp).references, (*c).references),
                (5, 5, 5)
            );

            event_payload_free(ep);

            assert_eq!(
                (crate::mux::session::session_test_reference_count(s), (*wp).references, (*c).references),
                (4, 4, 4)
            );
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
                let payload = &mut *ep;

                match site {
                    Site::Payload => {}
                    Site::Item => {
                        arm_interposer();
                        payload.set_int(b"item", 1);
                    }
                    Site::Name => {
                        arm_interposer();
                        payload.set_int(name.to_bytes(), 1);
                    }
                    Site::Value | Site::ValueNul => {
                        arm_interposer();
                        payload.set(b"value", &text);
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
