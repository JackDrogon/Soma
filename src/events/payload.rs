//! Typed event kinds and their owned notification data.
//!
//! [`Notification`] fixes each known event name at construction. Its data owns
//! retained registry keys rather than object pointers.

use crate::app::core::CoreState;
use crate::app::server_client::server_client_unref;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_find::{FindFlags, cmd_find_clear_state};
use crate::command::cmd_queue::QueueItemId;
use crate::mux::model::{ClientKey, ModelRegistry, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::platform::bytes::{ByteWriter, c_string_bytes, try_build_bytes};
use bstr::{BStr, BString, ByteSlice};
use std::mem;
use std::rc::Rc;
use std::sync::Weak;

use super::hooks::HookMonitorState;
use super::{events_out_of_memory, events_own};

pub use crate::format::FormatTree;
use crate::mux::window::WinLink;
use crate::mux::window::{window_pane_remove_ref, window_remove_ref};

/// Reads a pinned object's fields while the registry borrow is still active.
fn read_object<K, T, R>(
    core: &CoreState,
    key: K,
    resolve: for<'a> fn(&'a ModelRegistry, K) -> Option<&'a T>,
    read: impl FnOnce(&T) -> R,
) -> R {
    core.with_registry(|registry| {
        read(resolve(registry, key).expect("retained notification object disappeared"))
    })
}

#[derive(Default)]
struct PayloadTarget {
    cleanup: Weak<CoreState>,
    session: Option<SessionKey>,
    window: Option<WindowKey>,
    pane: Option<PaneKey>,
    window_index: Option<i32>,
}

impl Drop for PayloadTarget {
    fn drop(&mut self) {
        let Some(core) = self
            .cleanup
            .upgrade()
        else {
            return;
        };
        if let Some(key) = self.session {
            core.sessions()
                .unpin(key, b"event target");
        }
        if let Some(key) = self.window {
            window_remove_ref(&core, key, b"event target");
        }
        if let Some(key) = self.pane {
            window_pane_remove_ref(&core, key, b"event target");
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
    pub(crate) fn for_client(core: &CoreState, client: ClientKey) -> Box<Self> {
        let mut data = Self::new();
        let mut state = FindState::default();
        state.fill_from_client(core, Some(client), FindFlags::empty());
        data.set_target_keys(core, &state);
        data.set_client_key(core, b"client", client);
        data.add_find_state_items(core, &state);
        data
    }

    pub(crate) fn for_session(core: &CoreState, session: SessionKey) -> Box<Self> {
        let mut data = Self::new();
        if core.with_registry(|registry| {
            registry
                .session_records()
                .is_alive(session)
        }) {
            let mut state = FindState::default();
            state.fill_from_session(core, session, FindFlags::empty());
            data.set_target_keys(core, &state);
        }
        data.set_session_key(core, b"session", session);
        data
    }

    pub(crate) fn for_window(core: &CoreState, window: WindowKey) -> Box<Self> {
        let mut data = Self::new();
        let mut state = FindState::default();
        state.fill_from_window(core, window, FindFlags::empty());
        data.set_target_keys(core, &state);
        data.set_window_key(core, b"window", window);
        data
    }

    pub(crate) fn for_pane_key(core: &CoreState, pane: PaneKey) -> Box<Self> {
        let mut data = Self::new();
        let mut state = FindState::default();
        state.fill_from_pane(core, pane, FindFlags::empty());
        data.set_target_keys(core, &state);
        data.set_pane_key(core, b"pane", pane);
        let window = core.with_registry(|registry| {
            let pane = registry
                .pane(pane)
                .expect("event pane is registered");
            pane.window_key()
                .expect("event pane has a window")
        });
        data.set_window_key(core, b"window", window);
        data
    }

    pub(crate) fn for_winlink_key(core: &CoreState, key: WinLinkKey) -> Box<Self> {
        let mut data = Self::new();
        let (state, session, window, window_index) = core.with_registry(|registry| {
            let winlink = registry
                .winlink(key)
                .expect("event winlink is registered");
            let session = winlink
                .session_key()
                .expect("event winlink has a session");
            let window = winlink
                .window_key()
                .expect("event winlink has a window");
            let window_object = registry
                .window_storage(window)
                .expect("linked window is registered");
            let mut state = FindState::default();
            state.index = -1;
            state.set_session(registry.session(session));
            state.set_winlink(Some(winlink));
            state.set_window(Some(window_object));
            state.set_pane(
                window_object
                    .active_key()
                    .and_then(|key| registry.pane(key)),
            );
            (state, session, window, winlink.idx)
        });
        data.reserve_items(4);
        data.set_target_keys(core, &state);
        data.set_session_key(core, b"session", session);
        data.set_window_key(core, b"window", window);
        data.set_int(b"window_index", window_index);
        data
    }

    fn add_find_state_items(&mut self, core: &CoreState, state: &FindState) {
        let (session, window, pane, window_index) = core.with_registry(|registry| {
            (
                state
                    .session_key()
                    .filter(|&key| {
                        registry
                            .session(key)
                            .is_some()
                    }),
                state
                    .window_key()
                    .filter(|&key| {
                        registry
                            .window_storage(key)
                            .is_some()
                    }),
                state
                    .pane_key()
                    .filter(|&key| {
                        registry
                            .pane(key)
                            .is_some()
                    }),
                state
                    .winlink_key()
                    .and_then(|key| registry.winlink(key))
                    .map(|link| link.idx),
            )
        });
        if let Some(session) = session {
            self.set_session_key(core, b"session", session);
        }
        if let Some(window) = window {
            self.set_window_key(core, b"window", window);
        }
        if let Some(index) = window_index.or((state.index != -1).then_some(state.index)) {
            self.set_int(b"window_index", index);
        }
        if let Some(pane) = pane {
            self.set_pane_key(core, b"pane", pane);
        }
    }

    /// Allocates an empty event under the legacy payload allocation policy.
    pub(crate) fn new() -> Box<Self> {
        Box::try_new(Self {
            items: Vec::new(),
            target: PayloadTarget::default(),
        })
        .unwrap_or_else(|_| events_out_of_memory(size_of::<Self>()))
    }

    pub(super) fn reserve_items(&mut self, count: usize) {
        self.items
            .try_reserve(count)
            .unwrap_or_else(|_| events_out_of_memory(size_of::<PayloadItem>()));
    }

    /// Replaces the event target with typed registry identities retained until dispatch ends.
    pub(crate) fn set_target_keys(&mut self, core: &CoreState, state: &FindState) {
        self.target = PayloadTarget::default();
        let (session, window, pane, window_index) = core.with_registry(|registry| {
            let winlink = state
                .winlink_key()
                .and_then(|key| registry.winlink(key));
            let session = state
                .session_key()
                .filter(|&key| {
                    registry
                        .session(key)
                        .is_some()
                });
            let window = state
                .window_key()
                .filter(|&key| {
                    registry
                        .window_storage(key)
                        .is_some()
                });
            let pane = state
                .pane_key()
                .filter(|&key| {
                    registry
                        .pane(key)
                        .is_some()
                });
            (
                session.or_else(|| winlink.and_then(WinLink::session_key)),
                window.or_else(|| winlink.and_then(WinLink::window_key)),
                pane,
                winlink.map(|winlink| winlink.idx),
            )
        });
        core.with_registry_mut(|registry| {
            if let Some(key) = session {
                registry
                    .pin_session(key)
                    .unwrap_or_else(|_| crate::fatalx!("failed to pin session"));
            }
            if let Some(key) = window {
                registry
                    .pin_window(key)
                    .unwrap_or_else(|_| crate::fatalx!("failed to pin window"));
            }
            if let Some(key) = pane {
                registry
                    .pin_pane(key)
                    .unwrap_or_else(|_| crate::fatalx!("failed to pin pane"));
            }
        });
        self.target = PayloadTarget {
            cleanup: core.cleanup_token(),
            session,
            window,
            pane,
            window_index,
        };
    }

    /// Stores C-string bytes under `key`; both end at their first NUL.
    pub(crate) fn set(&mut self, key: &[u8], value: impl AsRef<[u8]>) {
        let value = c_string_bytes(value.as_ref());
        if let Ok(slot) = self.item_slot(key)
            && let PayloadValue::String(stored) = &mut self.items[slot].value
        {
            stored.clear();
            stored
                .try_reserve(value.len())
                .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"));
            stored.extend_from_slice(value);
            return;
        }
        let value = payload_build_bytes(|out| out.bytes(value));
        self.set_value(key, PayloadValue::String(value.into()));
    }

    /// Borrows the string stored under `key`.
    pub(crate) fn get(&self, key: &[u8]) -> Option<&BStr> {
        match self.value(key) {
            Some(PayloadValue::String(value)) => Some(value.as_bstr()),
            _ => None,
        }
    }

    pub(crate) fn set_time(&mut self, key: &[u8], value: i64) {
        self.set_value(key, PayloadValue::Time(value));
    }

    pub(crate) fn set_int(&mut self, key: &[u8], value: i32) {
        self.set_value(key, PayloadValue::Int(value));
    }

    pub(crate) fn set_uint(&mut self, key: &[u8], value: u32) {
        self.set_value(key, PayloadValue::Uint(value));
    }

    pub(crate) fn set_client_key(&mut self, core: &CoreState, name: &[u8], key: ClientKey) {
        core.with_registry_mut(|registry| registry.pin_client(key))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin client"));
        self.set_value(name, PayloadValue::Client(key, core.cleanup_token()));
    }

    /// The registry key of the client stored under `key`.
    pub(crate) fn client_key(&self, key: &[u8]) -> Option<ClientKey> {
        match self.value(key) {
            Some(PayloadValue::Client(client, _)) => Some(*client),
            _ => None,
        }
    }

    pub(crate) fn set_session_key(&mut self, core: &CoreState, name: &[u8], key: SessionKey) {
        core.with_registry_mut(|registry| registry.pin_session(key))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin session"));
        self.set_value(name, PayloadValue::Session(key, core.cleanup_token()));
    }

    /// The registry key of the session stored under `key`.
    pub(crate) fn session_key(&self, key: &[u8]) -> Option<SessionKey> {
        match self.value(key) {
            Some(PayloadValue::Session(session, _)) => Some(*session),
            _ => None,
        }
    }

    pub(crate) fn set_window_key(&mut self, core: &CoreState, name: &[u8], key: WindowKey) {
        core.with_registry_mut(|registry| registry.pin_window(key))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin window"));
        self.set_value(name, PayloadValue::Window(key, core.cleanup_token()));
    }

    /// The registry key of the window stored under `key`.
    pub(crate) fn window_key(&self, key: &[u8]) -> Option<WindowKey> {
        match self.value(key) {
            Some(PayloadValue::Window(window, _)) => Some(*window),
            _ => None,
        }
    }

    pub(crate) fn set_pane_key(&mut self, core: &CoreState, name: &[u8], key: PaneKey) {
        core.with_registry_mut(|registry| registry.pin_pane(key))
            .unwrap_or_else(|_| crate::fatalx!("failed to pin pane"));
        self.set_value(name, PayloadValue::Pane(key, core.cleanup_token()));
    }

    /// The registry key of the pane stored under `key`.
    pub(crate) fn pane_key(&self, key: &[u8]) -> Option<PaneKey> {
        match self.value(key) {
            Some(PayloadValue::Pane(pane, _)) => Some(*pane),
            _ => None,
        }
    }

    pub(super) fn set_hook_monitor(&mut self, monitor: &Rc<HookMonitorState>) {
        self.set_value(b"_hooks_monitor", PayloadValue::HookMonitor(Rc::clone(monitor)));
    }

    pub(crate) fn set_queue_item(&mut self, item: QueueItemId) {
        self.set_value(b"_cmdq_item", PayloadValue::QueueItem(item));
    }

    pub(crate) fn queue_item(&self) -> Option<QueueItemId> {
        match self.value(b"_cmdq_item") {
            Some(PayloadValue::QueueItem(id)) => Some(*id),
            _ => None,
        }
    }

    pub(super) fn hook_monitor(&self) -> Option<&Rc<HookMonitorState>> {
        match self.value(b"_hooks_monitor") {
            Some(PayloadValue::HookMonitor(monitor)) => Some(monitor),
            _ => None,
        }
    }

    /// Visits public items in bytewise key order.
    pub(crate) fn visit_public(&self, core: &CoreState, mut visit: impl FnMut(&BStr, &[u8])) {
        for item in &self.items {
            if !item.is_public() {
                continue;
            }
            if let PayloadValue::String(value) = &item.value {
                visit(
                    item.name
                        .as_bstr(),
                    value,
                );
                continue;
            }
            let printed = payload_value_bytes(core, &item.value);
            visit(
                item.name
                    .as_bstr(),
                c_string_bytes(&printed),
            );
        }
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
    Client(ClientKey, Weak<CoreState>),
    Session(SessionKey, Weak<CoreState>),
    Window(WindowKey, Weak<CoreState>),
    Pane(PaneKey, Weak<CoreState>),
    QueueItem(QueueItemId),
    HookMonitor(Rc<HookMonitorState>),
}

impl Drop for PayloadValue {
    fn drop(&mut self) {
        let cleanup = match self {
            Self::Client(_, cleanup)
            | Self::Session(_, cleanup)
            | Self::Window(_, cleanup)
            | Self::Pane(_, cleanup) => cleanup,
            _ => return,
        };
        let Some(core) = cleanup.upgrade() else { return };
        match self {
            Self::Client(key, _) => server_client_unref(&core, *key),
            Self::Session(key, _) => core
                .sessions()
                .unpin(*key, b"event value"),
            Self::Window(key, _) => window_remove_ref(&core, *key, b"event value"),
            Self::Pane(key, _) => window_pane_remove_ref(&core, *key, b"event value"),
            _ => unreachable!(),
        }
    }
}

/// Builds one run of raw payload bytes under `xvasprintf`'s policy: there is no
/// partial value worth showing, so a refused allocation is fatal.
fn payload_build_bytes(build: impl FnOnce(&mut ByteWriter)) -> Vec<u8> {
    try_build_bytes(build).unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"))
}

impl NotificationData {
    /// Reconstructs the retained find target for a hook invocation.
    pub(crate) fn get_target(&self, core: &CoreState, state: &mut FindState) -> bool {
        let stored = &self.target;
        let session = stored.session;
        let window = stored.window;
        let pane = stored.pane;
        let flags = state.flags;
        cmd_find_clear_state(state, flags);
        let (alive, winlink, pane_in_window) = core.with_registry(|registry| {
            let alive = session.is_some_and(|key| {
                registry
                    .session_records()
                    .is_alive(key)
            });
            let winlink = if alive {
                session
                    .and_then(|key| registry.session(key))
                    .and_then(|session| session.winlink_at_index(stored.window_index?))
                    .filter(|&key| {
                        registry
                            .winlink(key)
                            .and_then(WinLink::window_key)
                            == window
                    })
            } else {
                None
            };
            state.set_session(session.and_then(|key| registry.session(key)));
            state.set_window(window.and_then(|key| registry.window(key)));
            state.set_pane(pane.and_then(|key| registry.pane(key)));
            state.set_winlink(winlink.and_then(|key| registry.winlink(key)));
            state.index = winlink
                .and_then(|key| registry.winlink(key))
                .map_or(-1, |link| link.idx);
            let pane_in_window = pane.is_some_and(|pane| {
                window
                    .and_then(|key| registry.window(key))
                    .is_some_and(|window| window.has_pane(pane))
            });
            (alive, winlink, pane_in_window)
        });
        if state.is_valid(core) {
            return true;
        }
        if let (Some(winlink), Some(pane)) = (winlink, pane)
            && pane_in_window
        {
            state.fill_from_winlink_pane(core, winlink, pane, flags);
            if state.is_valid(core) {
                return true;
            }
        }
        if let Some(pane) = pane
            && state.fill_from_pane(core, pane, flags)
            && state.is_valid(core)
        {
            return true;
        }
        if let Some(winlink) = winlink {
            state.fill_from_winlink(core, winlink, flags);
            if state.is_valid(core) {
                return true;
            }
        }
        if let (Some(session), Some(window)) = (session, window)
            && alive
            && state.fill_from_session_window(core, session, window, flags)
            && state.is_valid(core)
        {
            return true;
        }
        if let Some(session) = session
            && alive
        {
            state.fill_from_session(core, session, flags);
            if state.is_valid(core) {
                return true;
            }
        }
        if state.fill_from_nothing(core, flags) {
            return true;
        }
        cmd_find_clear_state(state, flags);
        false
    }

    /// Stores `value` under `name`, releasing the previous retained value after installation.
    fn set_value(&mut self, name: &[u8], value: PayloadValue) {
        let name = c_string_bytes(name);
        let slot = self.item_slot(name);
        let replaced = match slot {
            Ok(slot) => Some(mem::replace(&mut self.items[slot].value, value)),
            Err(slot) => {
                self.items
                    .try_reserve(1)
                    .unwrap_or_else(|_| events_out_of_memory(size_of::<PayloadItem>()));
                self.items
                    .insert(
                        slot,
                        PayloadItem {
                            name: events_own(name),
                            value,
                        },
                    );
                None
            }
        };
        drop(replaced);
    }

    /// The value stored under `name`, borrowed from the payload for as long as the
    /// caller holds it.
    fn value(&self, name: &[u8]) -> Option<&PayloadValue> {
        let slot = self
            .item_slot(name)
            .ok()?;
        Some(&self.items[slot].value)
    }

    fn item_slot(&self, name: &[u8]) -> Result<usize, usize> {
        let name = c_string_bytes(name);
        self.items
            .binary_search_by(|item| {
                item.name
                    .as_slice()
                    .cmp(name)
            })
    }
}

/// Appends the bytes this value prints as.
fn payload_append_value(core: &CoreState, out: &mut ByteWriter, value: &PayloadValue) {
    match value {
        PayloadValue::String(text) => out.bytes(text.as_slice()),
        PayloadValue::Time(time) => write!(out, "{time}"),
        PayloadValue::Int(number) => write!(out, "{number}"),
        PayloadValue::Uint(number) => write!(out, "{number}"),
        PayloadValue::Client(key, _) => {
            read_object(core, *key, ModelRegistry::client, |client| out.bytes(client.name()));
        }
        // The id types already carry the `$`, `@` and `%` sigils a consumer
        // reads them by.
        PayloadValue::Session(key, _) => {
            let id = read_object(core, *key, ModelRegistry::session, |session| session.id);
            write!(out, "{id}");
        }
        PayloadValue::Window(key, _) => {
            let id = read_object(core, *key, ModelRegistry::window, |window| window.id);
            write!(out, "{id}");
        }
        PayloadValue::Pane(key, _) => {
            let id = read_object(core, *key, ModelRegistry::pane, |pane| pane.id);
            write!(out, "{id}");
        }
        PayloadValue::QueueItem(id) => write!(out, "{id:?}"),
        PayloadValue::HookMonitor(monitor) => write!(out, "{:p}", Rc::as_ptr(monitor)),
    }
}

fn payload_value_bytes(core: &CoreState, value: &PayloadValue) -> Vec<u8> {
    payload_build_bytes(|out| payload_append_value(core, out, value))
}

impl NotificationData {
    /// Publishes public items under one byte prefix.
    pub(crate) fn add_formats(&self, tree: &mut FormatTree, prefix: &[u8]) {
        let prefix = c_string_bytes(prefix);
        let mut format_name = Vec::new();
        for item in &self.items {
            if !item.is_public() {
                continue;
            }
            let key = item
                .name
                .as_slice();
            format_name.clear();
            format_name
                .try_reserve(prefix.len() + key.len() + 5)
                .unwrap_or_else(|_| crate::fatal!(nix::errno::Errno::ENOMEM, "xvasprintf"));
            format_name.extend_from_slice(prefix);
            format_name.extend_from_slice(key);
            let value = payload_value_bytes(tree.core(), &item.value);
            tree.add_owned(&format_name, value.into());

            // A session or window is published by id, which does not carry the
            // name a user typed, so that goes beside it.
            let object_name = match &item.value {
                PayloadValue::Session(key, _) => {
                    read_object(tree.core(), *key, ModelRegistry::session, |session| {
                        session
                            .name
                            .clone()
                    })
                }
                PayloadValue::Window(key, _) => {
                    read_object(tree.core(), *key, ModelRegistry::window, |window| {
                        window
                            .name
                            .clone()
                    })
                }
                _ => continue,
            };
            format_name.extend_from_slice(b"_name");
            tree.add_owned(&format_name, object_name);
        }
    }

    pub(crate) fn log_bytes(&self, core: &CoreState) -> Vec<u8> {
        payload_build_bytes(|out| {
            let items = self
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
                if let PayloadValue::QueueItem(id) = &item.value
                    && core
                        .command_queues()
                        .find_waiting(*id)
                        .is_none()
                {
                    out.bytes(b"(nil)");
                } else {
                    payload_append_value(core, out, &item.value);
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    //! What a payload keeps, what it replaces, and what it releases.
    //!
    //! Session and pane variants use registry-owned fixtures, so their keep-alive
    //! pins can be observed without standing up a session tree. All object counts
    //! start above zero: reaching zero is the owning module's business, not the
    //! payload's.

    use crate::app::server_client::Client;
    use crate::mux::PaneId;
    use crate::mux::session::fixtures::register_session;
    use crate::mux::window::Pane;

    use super::*;

    /// Typed readers for looking inside a payload; consumers walk it instead.
    impl NotificationData {
        fn printed(&self, core: &CoreState, name: &[u8]) -> Option<Vec<u8>> {
            self.value(name)
                .map(|value| payload_value_bytes(core, value))
        }

        fn time(&self, name: &[u8]) -> Option<i64> {
            match self.value(name) {
                Some(PayloadValue::Time(value)) => Some(*value),
                _ => None,
            }
        }

        fn int(&self, name: &[u8]) -> Option<i32> {
            match self.value(name) {
                Some(PayloadValue::Int(value)) => Some(*value),
                _ => None,
            }
        }

        fn uint(&self, name: &[u8]) -> Option<u32> {
            match self.value(name) {
                Some(PayloadValue::Uint(value)) => Some(*value),
                _ => None,
            }
        }
    }

    fn pane_reference_count(core: &CoreState, pane: PaneKey) -> usize {
        core.with_registry(|registry| registry.pane_pins(pane))
            .expect("test pane disappeared")
    }

    fn session_reference_count(core: &CoreState, session: SessionKey) -> usize {
        core.with_registry(|registry| registry.session_pins(session))
            .expect("test session disappeared")
    }

    fn test_pane(core: &CoreState, id: u32, references: usize) -> PaneKey {
        let model = core.handle();
        let mut owner = Box::new(Pane::empty());
        owner.id = PaneId::new(id);
        owner.model = Some(model);
        core.with_registry_mut(|registry| {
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
            debug_assert_eq!(
                registry
                    .pane(key)
                    .expect("new test pane disappeared")
                    .key,
                Some(key)
            );
            key
        })
    }

    fn test_client(core: &CoreState, name: &[u8], references: usize) -> ClientKey {
        let mut owner = Box::new(Client::empty());
        owner.name = Some(BString::from(name));
        owner.core_handle = Some(core.handle());
        core.with_registry_mut(|registry| {
            let key = registry
                .try_insert_client(owner)
                .unwrap_or_else(|_| panic!("test client registry is full"));
            registry
                .client_mut(key)
                .unwrap()
                .model_key = Some(key);
            for _ in 1..references {
                registry
                    .pin_client(key)
                    .expect("failed to pin test client");
            }
            key
        })
    }

    /// What a named item prints as. The payload hands the value over, so it is
    /// released by going out of scope here rather than by a free the caller owes.
    fn printed_bytes(core: &CoreState, payload: &NotificationData, name: &[u8]) -> Vec<u8> {
        payload
            .printed(core, name)
            .expect("the payload has an item under this name")
    }

    fn visited(core: &CoreState, payload: &NotificationData) -> Vec<(BString, Vec<u8>)> {
        let mut items = Vec::new();
        payload.visit_public(core, |name, value| {
            items.push((name.to_owned(), value.to_vec()));
        });
        items
    }

    mod constructors {
        use super::*;

        /// Given an existing target pin, when the target becomes empty, then only that pin is released.
        #[test]
        fn clearing_the_target_releases_its_pin_but_keeps_public_items() {
            // Given
            let core = CoreState::shared();
            let key = register_session(&core, 43, b"retained-\xff", 3);
            let target = core.with_registry(|registry| {
                let mut target = FindState::default();
                target.set_session(registry.session(key));
                target
            });
            let mut payload = NotificationData::new();
            payload.set_target_keys(&core, &target);
            payload.set_session_key(&core, b"session", key);
            assert_eq!(core.with_registry(|registry| registry.session_pins(key)), Some(5));

            // When
            payload.set_target_keys(&core, &FindState::default());

            // Then
            assert_eq!(core.with_registry(|registry| registry.session_pins(key)), Some(4));
            assert_eq!(printed_bytes(&core, &payload, b"session"), b"$43");
            drop(payload);
            assert_eq!(core.with_registry(|registry| registry.session_pins(key)), Some(3));
        }

        /// Given an unindexed retained session, when its close payload is built,
        /// then the session id is public and its pin lasts exactly as long as the payload.
        #[test]
        fn closed_session_payload_keeps_the_id_and_one_pin() {
            // Given
            let core = crate::app::core::test_core();
            let session = register_session(&core, 42, b"closed-\xff", 3);

            // When
            let data = NotificationData::for_session(&core, session);
            let mut notification = Notification::SessionClosed(data);
            notification.prepare();

            // Then
            assert_eq!(
                visited(&core, notification.data()),
                [
                    (BString::from(b"event"), b"session-closed".to_vec()),
                    (BString::from(b"session"), b"$42".to_vec()),
                ]
            );
            assert_eq!(session_reference_count(&core, session), 4);
            drop(notification);
            assert_eq!(session_reference_count(&core, session), 3);
        }
    }

    mod cleanup {
        use super::*;

        /// A registered pane with one fixture pin besides its own lifetime pin.
        fn retained_pane(core: &CoreState) -> (PaneKey, FindState) {
            core.with_registry_mut(|registry| {
                let mut pane = Box::new(Pane::empty());
                pane.model = Some(core.handle());
                let key = registry
                    .try_insert_pane(pane)
                    .unwrap_or_else(|_| panic!("pane registry full"));
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
                pane.key = Some(key);
                let mut target = FindState::default();
                target.set_pane(Some(pane));
                assert_eq!(registry.pin_pane(key), Ok(2));
                (key, target)
            })
        }

        /// Given retained target and value pins, when their root is already gone, then dropping is inert.
        #[test]
        fn payload_outliving_its_owner_does_not_access_the_root() {
            // Given
            let core = CoreState::shared();
            let cleanup = core.cleanup_token();
            let (key, target) = retained_pane(&core);
            let mut payload = NotificationData::new();
            payload.set_target_keys(&core, &target);
            payload.set_pane_key(&core, b"pane", key);
            assert_eq!(core.with_registry(|registry| registry.pane_pins(key)), Some(4));

            // When
            drop(core);

            // Then
            assert!(
                cleanup
                    .upgrade()
                    .is_none(),
                "payload kept the root alive"
            );
            drop(payload);
        }

        /// Given a sink owning a payload, when the driver shuts down, then both pins release before the root.
        #[test]
        fn shutdown_drains_captured_payloads_while_the_owner_is_strong() {
            crate::app::driver::run_role(|| async {
                // Given
                let mut driver = crate::app::driver::RoleDriver::start(crate::app::core::test_core()).unwrap();
                let core = driver
                    .io_context()
                    .core();
                let (key, target) = retained_pane(core);
                let mut payload = NotificationData::new();
                payload.set_target_keys(core, &target);
                payload.set_pane_key(core, b"pane", key);
                core.events()
                    .add_sink(b"cleanup", move |_| {
                        let _ = &payload;
                    });
                assert_eq!(core.with_registry(|registry| registry.pane_pins(key)), Some(4));

                // When
                driver
                    .shutdown()
                    .await
                    .unwrap();

                // Then
                assert_eq!(
                    driver
                        .io_context()
                        .core()
                        .with_registry(|registry| registry.pane_pins(key)),
                    Some(2)
                );
            })
            .unwrap();
        }
    }

    #[test]
    fn notification_kind_installs_the_event_item_without_losing_empty_values() {
        let core = CoreState::new();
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
            visited(&core, payload),
            [(BString::from(b"event"), b"pane-mode-changed".to_vec()), (BString::from(b"pane"), Vec::new()),]
        );
    }

    #[test]
    fn typed_target_retains_its_registry_object_until_the_event_drops() {
        let core = CoreState::shared();
        let session = register_session(&core, 21, b"target-session", 4);
        let state = core.with_registry(|registry| {
            let mut state = FindState::default();
            state.set_session(registry.session(session));
            state
        });

        let mut data = NotificationData::new();
        data.set_target_keys(&core, &state);
        assert_eq!(core.with_registry(|registry| registry.session_pins(session)), Some(5));

        drop(data);
        assert_eq!(core.with_registry(|registry| registry.session_pins(session)), Some(4));
    }

    #[test]
    fn replacing_string_reuses_its_name_value_and_item_storage() {
        let mut payload = NotificationData::new();
        payload.set(b"text", b"long first value");
        let name_address = payload.items[0]
            .name
            .as_ptr();
        let value_address = payload
            .get(b"text")
            .unwrap()
            .as_ptr();
        let capacity = payload
            .items
            .capacity();
        payload.set(b"text\0ignored", b"short\0ignored");
        assert_eq!(
            payload.items[0]
                .name
                .as_ptr(),
            name_address
        );
        assert_eq!(
            payload
                .get(b"text")
                .unwrap()
                .as_ptr(),
            value_address
        );
        assert_eq!(
            payload
                .items
                .capacity(),
            capacity
        );
        assert_eq!(payload.get(b"text"), Some(b"short".as_bstr()));
    }

    #[test]
    fn queue_item_logging_uses_the_supplied_root_without_an_installed_role() {
        let core = CoreState::new();
        let mut payload = NotificationData::new();
        payload.set_queue_item(QueueItemId::from_raw(1));
        assert_eq!(payload.log_bytes(&core), b"_cmdq_item=(nil)");
    }

    #[test]
    fn payload_printing_preserves_raw_empty_scalar_and_key_order_bytes() {
        let core = CoreState::new();
        let mut ep = NotificationData::new();
        let raw = [0xff_u8, b'=', 0];
        let payload = &mut *ep;

        payload.set_uint(b"z", u32::MAX);
        payload.set(b"raw", raw);
        payload.set_time(b"middle", i64::MIN);
        payload.set(b"empty", b"");
        payload.set_int(b"a", i32::MIN);

        assert_eq!(payload.get(b"raw"), Some(raw[..2].as_bstr()));
        assert_eq!(payload.get(b"empty"), Some(b"".as_bstr()));
        assert_eq!(payload.get(b"absent"), None);
        assert_eq!(payload.time(b"middle"), Some(i64::MIN));
        assert_eq!(payload.int(b"a"), Some(i32::MIN));
        assert_eq!(payload.uint(b"z"), Some(u32::MAX));
        assert_eq!(printed_bytes(&core, payload, b"raw"), &raw[..2]);
        assert_eq!(
            payload
                .printed(&core, b"raw")
                .as_ref()
                .map(|value| value
                    .as_slice()
                    .as_bstr()),
            Some(raw[..2].as_bstr())
        );
        assert_eq!(printed_bytes(&core, payload, b"empty"), b"");
        assert!(
            payload
                .printed(&core, b"absent")
                .is_none(),
            "a missing item must stay distinguishable from one that prints as nothing"
        );
        assert_eq!(
            printed_bytes(&core, payload, b"middle"),
            i64::MIN
                .to_string()
                .as_bytes()
        );
        assert_eq!(
            printed_bytes(&core, payload, b"a"),
            i32::MIN
                .to_string()
                .as_bytes()
        );
        assert_eq!(
            printed_bytes(&core, payload, b"z"),
            u32::MAX
                .to_string()
                .as_bytes()
        );

        let names: Vec<BString> = visited(&core, payload)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(
            names,
            [
                BString::from(b"a"),
                BString::from(b"empty"),
                BString::from(b"middle"),
                BString::from(b"raw"),
                BString::from(b"z"),
            ]
        );
        let mut byte_names = Vec::new();
        payload.visit_public(&core, |name, _| byte_names.push(name.to_owned()));
        assert_eq!(
            byte_names,
            [b"a".as_slice(), b"empty".as_slice(), b"middle".as_slice(), b"raw".as_slice(), b"z".as_slice(),]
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
        expected_log.extend_from_slice(b", raw=");
        expected_log.extend_from_slice(&raw[..2]);
        expected_log.extend_from_slice(b", z=");
        expected_log.extend_from_slice(
            u32::MAX
                .to_string()
                .as_bytes(),
        );
        assert_eq!(ep.log_bytes(&core), expected_log);

        drop(ep);
    }

    /// The names a payload sorts by are raw bytes, which `strcmp` ordered as
    /// unsigned. A name is also kept whole: an item is found by every byte of it,
    /// not by a prefix.
    #[test]
    fn payload_orders_and_finds_names_by_raw_unsigned_bytes() {
        let core = CoreState::new();
        let mut ep = NotificationData::new();
        let payload = &mut *ep;

        for (index, name) in (0_i32..).zip([c"\x7f", c"\xff", c"\x01", c"name", c"name_long"]) {
            payload.set_int(name.to_bytes(), index);
        }

        let names: Vec<BString> = visited(&core, payload)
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
        let core = CoreState::new();
        let mut ep = NotificationData::new();
        let payload = &mut *ep;
        payload.set(b"text\0ignored", b"kept\0dropped");

        assert_eq!(payload.get(b"text"), Some(b"kept".as_bstr()));
        assert_eq!(payload.get(b"text\0another"), Some(b"kept".as_bstr()));
        assert_eq!(printed_bytes(&core, payload, b"text"), b"kept");
        assert_eq!(payload.log_bytes(&core), b"text=kept");
        assert_eq!(visited(&core, payload), [(BString::from(b"text"), b"kept".to_vec())]);

        drop(ep);
    }

    /// Items whose name starts with `_` belong to the dispatcher, so a consumer
    /// walking the payload never sees them -- but naming one still finds it.
    #[test]
    fn payload_hides_internal_items_from_a_walk_but_not_from_a_lookup() {
        let core = CoreState::new();
        let mut ep = NotificationData::new();
        let payload = &mut *ep;

        payload.set_int(b"_internal", 3);
        payload.set_int(b"shown", 7);

        assert_eq!(visited(&core, payload), [(BString::from(b"shown"), b"7".to_vec())]);
        assert_eq!(payload.int(b"_internal"), Some(3));

        drop(ep);
    }

    /// Replacing an item under a name it already has leaves one value behind and
    /// releases the one it displaced, once, for every variant that owns something.
    #[test]
    fn payload_replacement_keeps_one_value_and_releases_the_displaced_one() {
        // Given
        let core = CoreState::shared();
        let mut payload = NotificationData::new();
        let old_session = register_session(&core, 1, b"old-session", 5);
        let new_session = register_session(&core, 2, b"new-session", 5);
        let old_pane = test_pane(&core, 3, 5);
        let new_pane = test_pane(&core, 4, 5);
        let old_client = test_client(&core, b"old-client", 5);
        let new_client = test_client(&core, b"new-client", 5);

        payload.set(b"value", b"first");
        payload.set_session_key(&core, b"session", old_session);
        payload.set_pane_key(&core, b"pane", old_pane);
        payload.set_client_key(&core, b"client", old_client);

        // When: a name keeps the last stored variant, even when a scalar displaces a string.
        payload.set_int(b"value", 9);
        payload.set_session_key(&core, b"session", new_session);
        payload.set_pane_key(&core, b"pane", new_pane);
        payload.set_client_key(&core, b"client", new_client);

        // Then
        assert_eq!(payload.get(b"value"), None);
        assert_eq!(payload.int(b"value"), Some(9));
        assert_eq!(payload.session_key(b"session"), Some(new_session));
        assert_eq!(payload.pane_key(b"pane"), Some(new_pane));
        assert_eq!(payload.client_key(b"client"), Some(new_client));

        assert_eq!(session_reference_count(&core, old_session), 5, "displaced session kept a reference");
        assert_eq!(pane_reference_count(&core, old_pane), 5, "displaced pane kept a reference");
        assert_eq!(
            crate::app::server_client::server_client_reference_count(&core, old_client),
            5,
            "displaced client kept a reference"
        );
        assert_eq!(session_reference_count(&core, new_session), 6);
        assert_eq!(pane_reference_count(&core, new_pane), 6);
        assert_eq!(crate::app::server_client::server_client_reference_count(&core, new_client), 6);

        assert_eq!(
            visited(&core, &payload),
            [
                (BString::from(b"client"), b"new-client".to_vec()),
                (BString::from(b"pane"), b"%4".to_vec()),
                (BString::from(b"session"), b"$2".to_vec()),
                (BString::from(b"value"), b"9".to_vec()),
            ]
        );

        // When / Then: releasing the replacement payload drops its new pins exactly once.
        drop(payload);
        assert_eq!(session_reference_count(&core, new_session), 5);
        assert_eq!(pane_reference_count(&core, new_pane), 5);
        assert_eq!(crate::app::server_client::server_client_reference_count(&core, new_client), 5);
    }

    /// Freeing a payload releases every object reference it took, once each.
    #[test]
    fn freeing_a_payload_releases_every_reference_exactly_once() {
        // Given
        let core = CoreState::shared();
        let mut payload = NotificationData::new();
        let session = register_session(&core, 11, b"session", 4);
        let pane = test_pane(&core, 12, 4);
        let client = test_client(&core, b"client", 4);

        payload.set_session_key(&core, b"session", session);
        payload.set_pane_key(&core, b"pane", pane);
        payload.set_client_key(&core, b"client", client);
        assert_eq!(
            (
                session_reference_count(&core, session),
                pane_reference_count(&core, pane),
                crate::app::server_client::server_client_reference_count(&core, client)
            ),
            (5, 5, 5)
        );

        // When
        drop(payload);

        // Then
        assert_eq!(
            (
                session_reference_count(&core, session),
                pane_reference_count(&core, pane),
                crate::app::server_client::server_client_reference_count(&core, client)
            ),
            (4, 4, 4)
        );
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
