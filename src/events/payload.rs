//! Typed event kinds and their owned notification data.
//!
//! [`Notification`] fixes each known event name at construction. Its data owns
//! retained registry keys rather than object pointers.

use crate::app::core::CoreHandle;
use crate::app::server_client::Client;
use crate::app::server_client::server_client_unref;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{
    cmd_find_clear_state, cmd_find_from_nothing, cmd_find_from_pane, cmd_find_from_session,
    cmd_find_from_session_window, cmd_find_from_winlink, cmd_find_from_winlink_pane, cmd_find_valid_state,
};
use crate::command::cmd_queue::QueueItemId;
use crate::mux::model::{ClientKey, ModelRegistry, PaneKey, SessionKey, WindowKey};
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use bstr::{BStr, BString, ByteSlice};
use core::ffi::c_void;
use std::{mem, ptr};

use super::{events_out_of_memory, events_own};

pub use crate::format::FormatTree;
pub use crate::mux::session::Session;
use crate::mux::session::{session_add_ref, session_alive, session_remove_ref};
pub use crate::mux::window::{Pane, WinLink, Window};
use crate::mux::window::{
    window_add_ref, window_has_pane, window_pane_add_ref, window_pane_remove_ref, window_remove_ref,
    winlink_find_by_index,
};

/// Resolves one object retained by the notification.
///
/// # Safety
/// The originating role must still own `core`, and the retained pin must keep
/// the object alive until the returned pointer is used.
unsafe fn resolve_object<K, T>(
    core: CoreHandle,
    key: K,
    resolve: for<'a> fn(&'a ModelRegistry, K) -> Option<&'a T>,
) -> *mut T {
    core.with_registry(|registry| {
        ptr::from_ref(resolve(registry, key).expect("retained notification object disappeared")).cast_mut()
    })
}

fn object_identity<K: Copy>(core: Option<CoreHandle>, key: Option<K>) -> (CoreHandle, K) {
    match (core, key) {
        (Some(core), Some(key)) => (core, key),
        _ => panic!("event object is not registered"),
    }
}

#[derive(Default)]
struct PayloadTarget {
    session: Option<(CoreHandle, SessionKey)>,
    window: Option<(CoreHandle, WindowKey)>,
    pane: Option<(CoreHandle, PaneKey)>,
    window_index: Option<i32>,
}

impl Drop for PayloadTarget {
    fn drop(&mut self) {
        // SAFETY: each stored key is pinned until this destructor releases it.
        unsafe {
            if let Some((core, key)) = self.session {
                let session = resolve_object(core, key, ModelRegistry::session);
                session_remove_ref(session, c"event target".as_ptr());
            }
            if let Some((core, key)) = self.window {
                let window = resolve_object(core, key, ModelRegistry::window);
                window_remove_ref(window, c"event target".as_ptr());
            }
            if let Some((core, key)) = self.pane {
                let pane = resolve_object(core, key, ModelRegistry::pane);
                window_pane_remove_ref(pane, c"event target".as_ptr());
            }
        }
    }
}

/// One typed event's values and retained target.
///
/// The type is nameable outside this module so a consumer can hold a payload,
/// but its storage is not: items are reached by name or by a walk, never by
/// reading this struct.
pub struct NotificationData {
    /// Items in name order, which is the order every consumer reads them in.
    items: Vec<PayloadItem>,
    target: PayloadTarget,
}

impl NotificationData {
    /// Allocates an empty event under the legacy payload allocation policy.
    pub(crate) fn new() -> Box<Self> {
        Box::try_new(Self {
            items: Vec::new(),
            target: PayloadTarget::default(),
        })
        .unwrap_or_else(|_| events_out_of_memory(size_of::<Self>()))
    }

    /// Replaces the event target with typed registry identities retained until dispatch ends.
    pub(crate) unsafe fn set_target(&mut self, state: &FindState) {
        self.target = PayloadTarget::default();
        let winlink = state.winlink();
        let mut session = state.session();
        let mut window = state.window();
        if let Some(winlink) = winlink.as_ref() {
            if session.is_null() {
                session = winlink.session();
            }
            if window.is_null() {
                window = winlink.window();
            }
            self.target
                .window_index = Some(winlink.idx);
        }
        if let Some(session) = session.as_mut() {
            let session = ptr::from_mut(session);
            session_add_ref(session, c"event target".as_ptr());
            let (core, key) = object_identity((*session).model, (*session).key);
            self.target
                .session = Some((core, key));
        }
        if let Some(window) = window.as_mut() {
            let window = ptr::from_mut(window);
            window_add_ref(window, c"event target".as_ptr());
            let (core, key) = object_identity((*window).model, (*window).key);
            self.target
                .window = Some((core, key));
        }
        if let Some(pane) = state
            .pane()
            .as_mut()
        {
            let pane = ptr::from_mut(pane);
            window_pane_add_ref(pane, c"event target".as_ptr());
            let (core, key) = object_identity((*pane).model, (*pane).key);
            self.target
                .pane = Some((core, key));
        }
    }

    /// Stores C-string bytes under `key`; both end at their first NUL.
    pub(crate) fn set(&mut self, key: &[u8], value: impl AsRef<[u8]>) {
        let value = c_string_bytes(value.as_ref());
        let value = payload_build_bytes(|out| out.bytes(value));
        payload_set(self, key, PayloadValue::String(value.into()));
    }

    /// Borrows the string stored under `key`.
    pub(crate) fn get(&self, key: &[u8]) -> Option<&BStr> {
        match payload_find(self, key) {
            Some(PayloadValue::String(value)) => Some(value.as_bstr()),
            _ => None,
        }
    }

    pub(crate) fn set_time(&mut self, key: &[u8], value: i64) {
        payload_set(self, key, PayloadValue::Time(value));
    }

    pub(crate) fn set_int(&mut self, key: &[u8], value: i32) {
        payload_set(self, key, PayloadValue::Int(value));
    }

    pub(crate) fn set_uint(&mut self, key: &[u8], value: u32) {
        payload_set(self, key, PayloadValue::Uint(value));
    }

    /// Retains `client` and stores it under `key`.
    pub(crate) fn set_client(&mut self, key: &[u8], client: &mut Client) {
        crate::app::server_client::server_client_add_ref(client);
        let (core, key_value) = object_identity(client.core_handle, client.model_key);
        payload_set(self, key, PayloadValue::Client(core, key_value));
    }

    pub(crate) fn client(&self, key: &[u8]) -> Option<*mut Client> {
        match payload_find(self, key) {
            // SAFETY: the value pins the client until the notification drops.
            Some(PayloadValue::Client(core, key)) => unsafe {
                Some(resolve_object(*core, *key, ModelRegistry::client))
            },
            _ => None,
        }
    }

    /// Retains `session` and stores it under `key`.
    pub(crate) fn set_session(&mut self, key: &[u8], session: &Session) {
        let session_pointer = ptr::from_ref(session).cast_mut();
        // SAFETY: the borrowed session is live and registered while this value takes its pin.
        unsafe { session_add_ref(session_pointer, c"event value".as_ptr()) };
        let (core, key_value) = object_identity(session.model, session.key);
        payload_set(self, key, PayloadValue::Session(core, key_value));
    }

    pub(crate) fn session(&self, key: &[u8]) -> Option<*mut Session> {
        match payload_find(self, key) {
            // SAFETY: the value pins the session until the notification drops.
            Some(PayloadValue::Session(core, key)) => unsafe {
                Some(resolve_object(*core, *key, ModelRegistry::session))
            },
            _ => None,
        }
    }

    /// Retains `window` and stores it under `key`.
    pub(crate) fn set_window(&mut self, key: &[u8], window: &Window) {
        let window_pointer = ptr::from_ref(window).cast_mut();
        // SAFETY: the borrowed window is live and registered while this value takes its pin.
        unsafe { window_add_ref(window_pointer, c"event value".as_ptr()) };
        let (core, key_value) = object_identity(window.model, window.key);
        payload_set(self, key, PayloadValue::Window(core, key_value));
    }

    pub(crate) fn window(&self, key: &[u8]) -> Option<*mut Window> {
        match payload_find(self, key) {
            // SAFETY: the value pins the window until the notification drops.
            Some(PayloadValue::Window(core, key)) => unsafe {
                Some(resolve_object(*core, *key, ModelRegistry::window))
            },
            _ => None,
        }
    }

    /// Retains `pane` and stores it under `key`.
    pub(crate) fn set_pane(&mut self, key: &[u8], pane: &mut Pane) {
        let pane_pointer = ptr::from_mut(pane);
        // SAFETY: the borrowed pane is live and registered while this value takes its pin.
        unsafe { window_pane_add_ref(pane_pointer, c"event value".as_ptr()) };
        let (core, key_value) = object_identity(pane.model, pane.key);
        payload_set(self, key, PayloadValue::Pane(core, key_value));
    }

    pub(crate) fn pane(&self, key: &[u8]) -> Option<*mut Pane> {
        match payload_find(self, key) {
            // SAFETY: the value pins the pane until the notification drops.
            Some(PayloadValue::Pane(core, key)) => unsafe {
                Some(resolve_object(*core, *key, ModelRegistry::pane))
            },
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

    pub(crate) fn set_queue_item(&mut self, item: QueueItemId) {
        payload_set(self, b"_cmdq_item", PayloadValue::QueueItem(item));
    }

    pub(crate) fn queue_item(&self) -> Option<QueueItemId> {
        match payload_find(self, b"_cmdq_item") {
            Some(PayloadValue::QueueItem(id)) => Some(*id),
            _ => None,
        }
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

    /// Visits public items in bytewise key order.
    pub(crate) fn visit_public(&self, mut visit: impl FnMut(&BStr, &[u8])) {
        for item in &self.items {
            if !item.is_public() {
                continue;
            }
            let printed = payload_value_bytes(&item.value);
            visit(
                item.name
                    .as_bstr(),
                c_string_bytes(&printed),
            );
        }
    }

    /// Publishes public items under one byte prefix.
    pub(crate) unsafe fn add_formats(&self, tree: *mut FormatTree, prefix: &[u8]) {
        payload_add_formats(self, tree, c_string_bytes(prefix));
    }

    /// Reconstructs the retained find target for a hook invocation.
    pub(crate) unsafe fn get_target(&self, state: &mut FindState) -> bool {
        payload_get_target(self, state)
    }

    pub(crate) fn log_bytes(&self) -> Vec<u8> {
        payload_log_bytes(self)
    }
}

macro_rules! define_notifications {
    ($($variant:ident => $name:expr,)+) => {
        /// A server event whose kind is known before it reaches subscribers.
        pub(crate) enum Notification {
            $($variant(Box<NotificationData>),)+
            Custom {
                name: BString,
                data: Box<NotificationData>,
            },
        }

        impl Notification {
            pub(crate) fn custom(name: &[u8], data: Box<NotificationData>) -> Self {
                Self::Custom {
                    name: events_own(name),
                    data,
                }
            }

            pub(crate) fn name(&self) -> &[u8] {
                match self {
                    $(Self::$variant(_) => $name,)+
                    Self::Custom { name, .. } => name,
                }
            }

            pub(crate) fn data(&self) -> &NotificationData {
                match self {
                    $(Self::$variant(data) => data,)+
                    Self::Custom { data, .. } => data,
                }
            }

            /// Installs the public event key immediately before dispatch, as tmux does.
            pub(crate) fn prepare(&mut self) {
                match self {
                    $(Self::$variant(data) => data.set(b"event", $name),)+
                    Self::Custom { name, data } => data.set(b"event", name),
                }
            }
        }
    };
}

define_notifications! {
    AlertActivity => b"alert-activity",
    AlertBell => b"alert-bell",
    AlertSilence => b"alert-silence",
    ClientActive => b"client-active",
    ClientAttached => b"client-attached",
    ClientCreated => b"client-created",
    ClientClosed => b"client-closed",
    ClientDetached => b"client-detached",
    ClientFocusIn => b"client-focus-in",
    ClientFocusOut => b"client-focus-out",
    ClientResized => b"client-resized",
    ClientSessionChanged => b"client-session-changed",
    ClientLightTheme => b"client-light-theme",
    ClientDarkTheme => b"client-dark-theme",
    MarkedPaneChanged => b"marked-pane-changed",
    PaneActivity => b"pane-activity",
    PaneBell => b"pane-bell",
    PaneCommandFinished => b"pane-command-finished",
    PaneCommandStarted => b"pane-command-started",
    PaneCreated => b"pane-created",
    PaneDied => b"pane-died",
    PaneExited => b"pane-exited",
    PaneFocusIn => b"pane-focus-in",
    PaneFocusOut => b"pane-focus-out",
    PaneModeChanged => b"pane-mode-changed",
    PaneModeEntered => b"pane-mode-entered",
    PaneModeExited => b"pane-mode-exited",
    PaneMoved => b"pane-moved",
    PanePromptClosed => b"pane-prompt-closed",
    PanePromptOpened => b"pane-prompt-opened",
    PaneResized => b"pane-resized",
    PaneSetClipboard => b"pane-set-clipboard",
    PaneShellPrompt => b"pane-shell-prompt",
    PaneTitleChanged => b"pane-title-changed",
    SessionClosed => b"session-closed",
    SessionCreated => b"session-created",
    SessionAddedToGroup => b"session-added-to-group",
    SessionRenamed => b"session-renamed",
    SessionRemovedFromGroup => b"session-removed-from-group",
    SessionWindowChanged => b"session-window-changed",
    WindowCreated => b"window-created",
    WindowClosed => b"window-closed",
    WindowLayoutChanged => b"window-layout-changed",
    WindowLinked => b"window-linked",
    WindowPaneChanged => b"window-pane-changed",
    WindowRenamed => b"window-renamed",
    WindowResized => b"window-resized",
    WindowUnzoomed => b"window-unzoomed",
    WindowZoomed => b"window-zoomed",
    WindowUnlinked => b"window-unlinked",
    PasteBufferChanged => b"paste-buffer-changed",
    PasteBufferDeleted => b"paste-buffer-deleted",
}

struct PayloadItem {
    name: BString,
    value: PayloadValue,
}

impl PayloadItem {
    /// Whether a consumer may see this item. A leading `_` marks the items a
    /// payload carries for the dispatcher itself, such as `_cmdq_item` and
    /// `_hooks_monitor`.
    fn is_public(&self) -> bool {
        self.name
            .first()
            != Some(&b'_')
    }
}

/// A payload item's value, together with the one reference or allocation that
/// item is responsible for releasing.
enum PayloadValue {
    String(BString),
    Time(i64),
    Int(i32),
    Uint(u32),
    Client(CoreHandle, ClientKey),
    Session(CoreHandle, SessionKey),
    Window(CoreHandle, WindowKey),
    Pane(CoreHandle, PaneKey),
    QueueItem(QueueItemId),
    Pointer {
        ptr: *mut c_void,
        release: Option<Box<dyn FnOnce()>>,
    },
}

impl Drop for PayloadValue {
    fn drop(&mut self) {
        // SAFETY: object values retain their registry object until this destructor releases it.
        unsafe {
            match self {
                Self::Client(core, key) => {
                    server_client_unref(resolve_object(*core, *key, ModelRegistry::client))
                }
                Self::Session(core, key) => {
                    let session = resolve_object(*core, *key, ModelRegistry::session);
                    session_remove_ref(session, c"event value".as_ptr());
                }
                Self::Window(core, key) => {
                    let window = resolve_object(*core, *key, ModelRegistry::window);
                    window_remove_ref(window, c"event value".as_ptr());
                }
                Self::Pane(core, key) => {
                    let pane = resolve_object(*core, *key, ModelRegistry::pane);
                    window_pane_remove_ref(pane, c"event value".as_ptr());
                }
                Self::Pointer {
                    release,
                    ..
                } => {
                    if let Some(release) = release.take() {
                        release();
                    }
                }
                Self::String(_) | Self::Time(_) | Self::Int(_) | Self::Uint(_) | Self::QueueItem(_) => {}
            }
        }
    }
}

/// Builds one run of raw payload bytes under `xvasprintf`'s policy: there is no
/// partial value worth showing, so a refused allocation is fatal.
fn payload_build_bytes(build: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
    try_build_bytes(build).unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"))
}

unsafe fn payload_get_target(payload: &NotificationData, state: &mut FindState) -> bool {
    let stored = &payload.target;
    let session = match stored.session {
        Some((core, key)) => resolve_object(core, key, ModelRegistry::session),
        None => ptr::null_mut(),
    };
    let window = match stored.window {
        Some((core, key)) => resolve_object(core, key, ModelRegistry::window),
        None => ptr::null_mut(),
    };
    let pane = match stored.pane {
        Some((core, key)) => resolve_object(core, key, ModelRegistry::pane),
        None => ptr::null_mut(),
    };
    let mut winlink: *mut WinLink = ptr::null_mut();
    let flags = state.flags;
    if let Some(window_index) = stored.window_index
        && !session.is_null()
        && !window.is_null()
        && session_alive(session) != 0
    {
        winlink = winlink_find_by_index(&raw mut (*session).windows, window_index);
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
        return true;
    }
    if let Some(link) = winlink.as_ref()
        && !pane.is_null()
        && window_has_pane(link.window(), pane) != 0
    {
        cmd_find_from_winlink_pane(state, winlink, pane, flags);
        if cmd_find_valid_state(state) != 0 {
            return true;
        }
    }
    if !pane.is_null() && cmd_find_from_pane(state, pane, flags) == 0 && cmd_find_valid_state(state) != 0 {
        return true;
    }
    if !winlink.is_null() {
        cmd_find_from_winlink(state, winlink, flags);
        if cmd_find_valid_state(state) != 0 {
            return true;
        }
    }
    if !session.is_null()
        && !window.is_null()
        && session_alive(session) != 0
        && cmd_find_from_session_window(state, session, window, flags) == 0
        && cmd_find_valid_state(state) != 0
    {
        return true;
    }
    if !session.is_null() && session_alive(session) != 0 {
        cmd_find_from_session(state, session, flags);
        if cmd_find_valid_state(state) != 0 {
            return true;
        }
    }
    if cmd_find_from_nothing(state, flags) == 0 {
        return true;
    }
    cmd_find_clear_state(state, flags);
    false
}

/// Stores `value` under `name`, replacing whatever was there.
fn payload_set(payload: &mut NotificationData, name: &[u8], value: PayloadValue) {
    let name = events_own(name);

    // Step 1: install the new value and take the replaced one out of the
    // payload.
    let replaced = payload_install(payload, name, value);

    // Step 2: release it only once the payload is no longer borrowed, so a
    // pointer's free callback cannot reach a payload that is mid-update.
    drop(replaced);
}

fn payload_install(payload: &mut NotificationData, name: BString, value: PayloadValue) -> Option<PayloadValue> {
    let slot = payload
        .items
        .binary_search_by(|item| {
            item.name
                .cmp(&name)
        });
    match slot {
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
fn payload_find<'a>(payload: &'a NotificationData, name: &[u8]) -> Option<&'a PayloadValue> {
    let name = c_string_bytes(name);
    let slot = payload
        .items
        .binary_search_by(|item| {
            item.name
                .as_slice()
                .cmp(name)
        })
        .ok()?;
    Some(&payload.items[slot].value)
}

/// Appends the bytes this value prints as.
fn payload_append_value(out: &mut ByteWriter, value: &PayloadValue) {
    // SAFETY: object values pin their registry objects for the notification's lifetime.
    unsafe {
        match value {
            PayloadValue::String(text) => out.bytes(text.as_slice()),
            PayloadValue::Time(time) => write!(out, "{time}"),
            PayloadValue::Int(number) => write!(out, "{number}"),
            PayloadValue::Uint(number) => write!(out, "{number}"),
            PayloadValue::Client(core, key) => {
                out.bytes((*resolve_object(*core, *key, ModelRegistry::client)).name())
            }
            // The id types already carry the `$`, `@` and `%` sigils a consumer
            // reads them by.
            PayloadValue::Session(core, key) => {
                write!(out, "{}", (*resolve_object(*core, *key, ModelRegistry::session)).id)
            }
            PayloadValue::Window(core, key) => {
                write!(out, "{}", (*resolve_object(*core, *key, ModelRegistry::window)).id)
            }
            PayloadValue::Pane(core, key) => {
                write!(out, "{}", (*resolve_object(*core, *key, ModelRegistry::pane)).id)
            }
            PayloadValue::QueueItem(id) => {
                let core = crate::app::core::current_core().state();
                if core
                    .find_waiting(*id)
                    .is_some()
                {
                    write!(out, "{id:?}");
                } else {
                    out.bytes(b"(nil)");
                }
            }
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

unsafe fn payload_add_formats(payload: &NotificationData, ft: *mut FormatTree, prefix: &[u8]) {
    // SAFETY: the caller owns the format tree for the duration of this publication.
    let tree = &mut *ft;
    for item in &payload.items {
        if !item.is_public() {
            continue;
        }
        let key = item
            .name
            .as_slice();
        let name = payload_build_bytes(|out| {
            out.bytes(prefix);
            out.bytes(key);
        });
        let value = payload_value_bytes(&item.value);
        tree.add_owned(&name, value.into());

        // A session or window is published by id, which does not carry the
        // name a user typed, so that goes beside it.
        let object_name = match &item.value {
            PayloadValue::Session(core, key) => (*resolve_object(*core, *key, ModelRegistry::session))
                .name
                .as_slice(),
            PayloadValue::Window(core, key) => (*resolve_object(*core, *key, ModelRegistry::window))
                .name
                .as_slice(),
            _ => continue,
        };
        let name = payload_build_bytes(|out| {
            out.bytes(prefix);
            out.bytes(key);
            out.bytes(b"_name");
        });
        tree.add(&name, |message| message.bytes(object_name));
    }
}

fn payload_log_bytes(payload: &NotificationData) -> Vec<u8> {
    payload_build_bytes(|out| {
        let items = payload
            .items
            .iter();
        for (index, item) in items.enumerate() {
            if index != 0 {
                out.bytes(b", ");
            }
            out.bytes(
                item.name
                    .as_slice(),
            );
            out.bytes(b"=");
            payload_append_value(out, &item.value);
        }
    })
}

#[cfg(test)]
mod tests {
    //! What a payload keeps, what it replaces, and what it releases.
    //!
    //! Session and pane variants use registry-owned fixtures, so their keep-alive
    //! pins can be observed without standing up a session tree. All object counts
    //! start above zero: reaching zero is the owning module's business, not the
    //! payload's.

    use std::sync::atomic::{AtomicUsize, Ordering};

    use crate::mux::PaneId;

    use super::*;

    /// Typed readers for looking inside a payload; consumers walk it instead.
    impl NotificationData {
        fn printed(&self, name: &[u8]) -> Option<Vec<u8>> {
            payload_find(self, name).map(payload_value_bytes)
        }

        fn time(&self, name: &[u8]) -> Option<i64> {
            match payload_find(self, name) {
                Some(PayloadValue::Time(value)) => Some(*value),
                _ => None,
            }
        }

        fn int(&self, name: &[u8]) -> Option<i32> {
            match payload_find(self, name) {
                Some(PayloadValue::Int(value)) => Some(*value),
                _ => None,
            }
        }

        fn uint(&self, name: &[u8]) -> Option<u32> {
            match payload_find(self, name) {
                Some(PayloadValue::Uint(value)) => Some(*value),
                _ => None,
            }
        }
    }

    macro_rules! pane_reference_count {
        ($pane:expr) => {{
            let pane = &*$pane;
            let model = pane.model.expect("registered test pane has no model");
            let key = pane.key.expect("registered test pane has no key");
            model.with_registry(|registry| registry.pane_pins(key)).expect("test pane disappeared")
        }};
    }

    fn test_session(id: u32, name: &'static [u8], references: usize) -> *mut Session {
        let core = Box::leak(Box::new(crate::app::core::CoreState::new()));
        unsafe { crate::mux::session::session_test_fixture(core.handle(), id, name, references) }
    }

    unsafe fn test_pane(id: u32, references: usize) -> *mut Pane {
        let core = Box::leak(Box::new(crate::app::core::CoreState::new()));
        let model = core.handle();
        let mut owner = Box::new(Pane::empty());
        owner.id = PaneId::new(id);
        owner.model = Some(model);
        let pane_pointer = owner.as_mut() as *mut Pane;
        let key = model.with_registry(|registry| {
            let key = registry
                .try_insert_pane(owner)
                .unwrap_or_else(|_| panic!("test pane registry is full"));
            registry
                .pane_mut(key)
                .expect("new test pane disappeared")
                .key = Some(key);
            let mut current = registry
                .pane_pins(key)
                .expect("new test pane disappeared");
            while current < references {
                current = registry
                    .pin_pane(key)
                    .expect("failed to pin test pane");
            }
            while current > references {
                current = registry
                    .unpin_pane(key)
                    .expect("failed to unpin test pane");
            }
            key
        });
        debug_assert_eq!((*pane_pointer).key, Some(key));
        pane_pointer
    }

    fn test_client(name: &[u8], references: usize) -> *mut Client {
        let core = Box::leak(Box::new(crate::app::core::CoreState::new()));
        let model = core.handle();
        let mut owner = Box::new(Client::empty());
        owner.name = Some(BString::from(name));
        owner.core_handle = Some(model);
        let client_pointer = owner.as_mut() as *mut Client;
        unsafe {
            let key = model
                .with_registry(|registry| registry.try_insert_client(owner))
                .unwrap_or_else(|_| panic!("test client registry is full"));
            (*client_pointer).model_key = Some(key);
            for _ in 1..references {
                model
                    .with_registry(|registry| registry.pin_client(key))
                    .expect("failed to pin test client");
            }
        }
        client_pointer
    }

    /// What a named item prints as. The payload hands the value over, so it is
    /// released by going out of scope here rather than by a free the caller owes.
    fn printed_bytes(payload: &NotificationData, name: &[u8]) -> Vec<u8> {
        payload
            .printed(name)
            .expect("the payload has an item under this name")
            .to_vec()
    }

    fn visited(payload: &NotificationData) -> Vec<(BString, Vec<u8>)> {
        let mut items = Vec::new();
        payload.visit_public(|name, value| {
            items.push((name.to_owned(), value.to_vec()));
        });
        items
    }

    #[test]
    fn notification_kind_installs_the_event_item_without_losing_empty_values() {
        let mut data = NotificationData::new();
        data.set(b"pane", b"");

        let mut notification = Notification::PaneModeChanged(data);
        notification.prepare();
        let payload = notification.data();

        assert_eq!(notification.name(), b"pane-mode-changed");
        assert_eq!(payload.get(b"event"), Some(b"pane-mode-changed".as_bstr()));
        assert_eq!(payload.get(b"pane"), Some(b"".as_bstr()));
        assert_eq!(payload.get(b"missing"), None);
        assert_eq!(
            visited(&payload),
            [(BString::from(b"event"), b"pane-mode-changed".to_vec()), (BString::from(b"pane"), Vec::new()),]
        );
    }

    #[test]
    fn typed_target_retains_its_registry_object_until_the_event_drops() {
        unsafe {
            let session = test_session(21, b"target-session", 4);
            let mut state = FindState::default();
            state.set_session(session.as_ref());

            let mut data = NotificationData::new();
            data.set_target(&state);
            assert_eq!(crate::mux::session::session_test_reference_count(session), 5);

            drop(data);
            assert_eq!(crate::mux::session::session_test_reference_count(session), 4);
        }
    }

    #[test]
    fn payload_printing_preserves_raw_empty_scalar_and_key_order_bytes() {
        let mut ep = NotificationData::new();
        let raw = [0xff_u8, b'=', 0];
        let payload = &mut *ep;

        payload.set_uint(b"z", u32::MAX);
        payload.set(b"raw", raw);
        payload.set_time(b"middle", i64::MIN);
        payload.set(b"empty", b"");
        payload.set_int(b"a", i32::MIN);
        payload.set_pointer(b"pointer", 0x1234_usize as *mut c_void, None);
        payload.set_pointer(b"null", ptr::null_mut::<c_void>(), None);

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

        drop(ep);
    }

    /// The names a payload sorts by are raw bytes, which `strcmp` ordered as
    /// unsigned. A name is also kept whole: an item is found by every byte of it,
    /// not by a prefix.
    #[test]
    fn payload_orders_and_finds_names_by_raw_unsigned_bytes() {
        let mut ep = NotificationData::new();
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

        drop(ep);
    }

    /// A string value ends at its first NUL, which is where `xvasprintf`'s result
    /// ended. Everything that reads it back sees the same cut.
    #[test]
    fn payload_string_values_end_at_their_first_nul() {
        let mut ep = NotificationData::new();
        let payload = &mut *ep;
        payload.set(b"text\0ignored", b"kept\0dropped");

        assert_eq!(payload.get(b"text"), Some(b"kept".as_bstr()));
        assert_eq!(payload.get(b"text\0another"), Some(b"kept".as_bstr()));
        assert_eq!(printed_bytes(payload, b"text"), b"kept");
        assert_eq!(payload_log_bytes(payload), b"text=kept");
        assert_eq!(visited(payload), [(BString::from(b"text"), b"kept".to_vec())]);

        drop(ep);
    }

    /// Items whose name starts with `_` belong to the dispatcher, so a consumer
    /// walking the payload never sees them -- but naming one still finds it.
    #[test]
    fn payload_hides_internal_items_from_a_walk_but_not_from_a_lookup() {
        let mut ep = NotificationData::new();
        let owner = 0x2000_usize as *mut c_void;
        let payload = &mut *ep;

        payload.set_pointer(b"_cmdq_item", owner, None);
        payload.set_int(b"shown", 7);

        assert_eq!(visited(payload), [(BString::from(b"shown"), b"7".to_vec())]);
        assert_eq!(payload.pointer(b"_cmdq_item"), Some(owner));

        drop(ep);
    }

    static REPLACED_POINTER_FREES: AtomicUsize = AtomicUsize::new(0);

    /// Replacing an item under a name it already has leaves one value behind and
    /// releases the one it displaced, once, for every variant that owns something.
    #[test]
    fn payload_replacement_keeps_one_value_and_releases_the_displaced_one() {
        unsafe {
            let mut ep = NotificationData::new();
            let old_session = test_session(1, b"old-session", 5);
            let new_session = test_session(2, b"new-session", 5);
            let old_pane = test_pane(3, 5);
            let new_pane = test_pane(4, 5);
            let old_client = test_client(b"old-client", 5);
            let new_client = test_client(b"new-client", 5);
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
            assert_eq!(pane_reference_count!(old_pane), 5, "displaced pane kept a reference");
            assert_eq!(
                crate::app::server_client::server_client_reference_count(&*old_client),
                5,
                "displaced client kept a reference"
            );
            assert_eq!(crate::mux::session::session_test_reference_count(new_session), 6);
            assert_eq!(pane_reference_count!(new_pane), 6);
            assert_eq!(crate::app::server_client::server_client_reference_count(&*new_client), 6);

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

            drop(ep);
            assert_eq!(REPLACED_POINTER_FREES.load(Ordering::Relaxed), 1);
            assert_eq!(crate::mux::session::session_test_reference_count(new_session), 5);
            assert_eq!(pane_reference_count!(new_pane), 5);
            assert_eq!(crate::app::server_client::server_client_reference_count(&*new_client), 5);
        }
    }

    static FREED_POINTER_FREES: AtomicUsize = AtomicUsize::new(0);

    /// Freeing a payload releases every reference it took, once each, and runs a
    /// pointer's callback once.
    #[test]
    fn freeing_a_payload_releases_every_reference_exactly_once() {
        unsafe {
            let mut ep = NotificationData::new();
            let s = test_session(11, b"session", 4);
            let wp = test_pane(12, 4);
            let c = test_client(b"client", 4);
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
                (
                    crate::mux::session::session_test_reference_count(s),
                    pane_reference_count!(wp),
                    crate::app::server_client::server_client_reference_count(&*c)
                ),
                (5, 5, 5)
            );

            drop(ep);

            assert_eq!(
                (
                    crate::mux::session::session_test_reference_count(s),
                    pane_reference_count!(wp),
                    crate::app::server_client::server_client_reference_count(&*c)
                ),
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
        }

        const SITES: [Site; 4] = [Site::Payload, Site::Item, Site::Name, Site::Value];

        impl Site {
            fn case(self) -> &'static str {
                match self {
                    Self::Payload => "payload",
                    Self::Item => "item",
                    Self::Name => "name",
                    Self::Value => "value",
                }
            }

            fn child_test(self) -> &'static str {
                match self {
                    Self::Payload => "events::payload::tests::allocation::payload_child",
                    Self::Item => "events::payload::tests::allocation::item_child",
                    Self::Name => "events::payload::tests::allocation::name_child",
                    Self::Value => "events::payload::tests::allocation::value_child",
                }
            }

            /// Byte count the interposer refuses, which is the real reservation rather
            /// than the size the diagnostic quotes.
            fn fail_size(self) -> usize {
                match self {
                    Self::Payload => size_of::<NotificationData>(),
                    Self::Item => item_reserve_malloc_size(),
                    Self::Name => NAME_SIZE,
                    Self::Value => MESSAGE_SIZE,
                }
            }

            /// Text the refused reservation is fatal under, kept from the allocator C
            /// used at that step.
            fn expected_fatal(self) -> String {
                match self {
                    Self::Payload => format!(
                        "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                        size_of::<NotificationData>()
                    ),
                    Self::Item => format!(
                        "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                        size_of::<PayloadItem>()
                    ),
                    Self::Name => "fatal: Cannot allocate memory: xstrdup".to_owned(),
                    Self::Value => "fatal: Cannot allocate memory: xvasprintf".to_owned(),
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
            log_add_level();
            log_open(b"event-payload-allocation");

            // Both payloads are built with spare capacity, before arming, so neither
            // their own buffers nor their lengths can be confused with the reservation
            // under test.
            let mut text = Vec::with_capacity(2 * MESSAGE_SIZE);
            text.resize(MESSAGE_SIZE, b'x');
            let mut name = Vec::with_capacity(2 * NAME_SIZE);
            name.resize(NAME_SIZE, b'n');
            let name = std::ffi::CString::new(name).expect("the long name has no NUL");

            if site == Site::Payload {
                arm_interposer();
            }
            let mut ep = NotificationData::new();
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
                Site::Value => {
                    arm_interposer();
                    payload.set(b"value", &text);
                }
            }

            std::fs::write(PROCEEDED, b"1").expect("failed to record payload allocation progress");
            drop(ep);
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
    }
}
