//! Typed event kinds and their owned notification data.
//!
//! [`Notification`] fixes each known event name at construction. Its data owns
//! retained registry keys rather than object pointers.

use crate::app::core::CoreState;
use crate::app::server_client::ClientView;
use crate::command::cmd_find::FindFlags;
pub use crate::command::cmd_find::FindState;
use crate::command::cmd_queue::QueueItemId;
use crate::mux::model::{ClientKey, ModelRegistry, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::platform::bytes::{ByteWriter, build_bytes, c_string_bytes};
use bstr::{BStr, BString, ByteSlice};
use std::mem;
use std::rc::Rc;
use std::sync::Weak;

use super::events_own;
use super::hooks::HookMonitorState;

pub use crate::format::FormatTree;
use crate::mux::window::WinLink;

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
            core.windows()
                .release_window(key, b"event target");
        }
        if let Some(key) = self.pane {
            core.panes()
                .release_pane(key, b"event target");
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
            state.set_index(None);
            state.set_session(registry.session(session));
            state.set_winlink(Some(winlink));
            state.set_window(Some(window_object));
            state.set_pane(
                window_object
                    .active_key()
                    .and_then(|key| registry.pane(key)),
            );
            (state, session, window, winlink.index())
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
                    .map(|link| link.index()),
            )
        });
        if let Some(session) = session {
            self.set_session_key(core, b"session", session);
        }
        if let Some(window) = window {
            self.set_window_key(core, b"window", window);
        }
        if let Some(index) = window_index.or(state.index()) {
            self.set_int(b"window_index", index);
        }
        if let Some(pane) = pane {
            self.set_pane_key(core, b"pane", pane);
        }
    }

    /// Creates an empty notification payload.
    pub(crate) fn new() -> Box<Self> {
        Box::new(Self {
            items: Vec::new(),
            target: PayloadTarget::default(),
        })
    }

    pub(super) fn reserve_items(&mut self, count: usize) {
        self.items
            .reserve(count);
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
                winlink.map(|winlink| winlink.index()),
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
            stored.extend_from_slice(value);
            return;
        }
        let value = build_bytes(|out| out.bytes(value));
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
            let printed = item
                .value
                .to_bytes(core);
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
            Self::Client(key, _) => ClientView::new(&core, *key).release(),
            Self::Session(key, _) => core
                .sessions()
                .unpin(*key, b"event value"),
            Self::Window(key, _) => core
                .windows()
                .release_window(*key, b"event value"),
            Self::Pane(key, _) => core
                .panes()
                .release_pane(*key, b"event value"),
            _ => unreachable!(),
        }
    }
}

impl NotificationData {
    /// Reconstructs the retained find target for a hook invocation.
    pub(crate) fn get_target(&self, core: &CoreState, state: &mut FindState) -> bool {
        let stored = &self.target;
        let session = stored.session;
        let window = stored.window;
        let pane = stored.pane;
        let flags = state.flags;
        state.clear(flags);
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
            let index = winlink
                .and_then(|key| registry.winlink(key))
                .map(|link| link.index());
            state.set_index(index);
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
        state.clear(flags);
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

impl PayloadValue {
    /// Appends the bytes this value prints as.
    fn append_bytes(&self, core: &CoreState, out: &mut ByteWriter) {
        match self {
            Self::String(text) => out.bytes(text.as_slice()),
            Self::Time(time) => write!(out, "{time}"),
            Self::Int(number) => write!(out, "{number}"),
            Self::Uint(number) => write!(out, "{number}"),
            Self::Client(key, _) => {
                read_object(core, *key, ModelRegistry::client, |client| out.bytes(client.name()));
            }
            // The id types already carry the `$`, `@` and `%` sigils a consumer reads them by.
            Self::Session(key, _) => {
                let id = read_object(core, *key, ModelRegistry::session, |session| session.id());
                write!(out, "{id}");
            }
            Self::Window(key, _) => {
                let id = read_object(core, *key, ModelRegistry::window, |window| window.id());
                write!(out, "{id}");
            }
            Self::Pane(key, _) => {
                let id = read_object(core, *key, ModelRegistry::pane, |pane| pane.id());
                write!(out, "{id}");
            }
            Self::QueueItem(id) => write!(out, "{id:?}"),
            Self::HookMonitor(monitor) => write!(out, "{:p}", Rc::as_ptr(monitor)),
        }
    }

    fn to_bytes(&self, core: &CoreState) -> Vec<u8> {
        build_bytes(|out| self.append_bytes(core, out))
    }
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
            format_name.reserve(prefix.len() + key.len() + 5);
            format_name.extend_from_slice(prefix);
            format_name.extend_from_slice(key);
            let value = item
                .value
                .to_bytes(tree.core());
            tree.add_owned(&format_name, value.into());

            // A session or window is published by id, which does not carry the
            // name a user typed, so that goes beside it.
            let object_name = match &item.value {
                PayloadValue::Session(key, _) => {
                    read_object(tree.core(), *key, ModelRegistry::session, |session| {
                        BString::from(session.name())
                    })
                }
                PayloadValue::Window(key, _) => {
                    read_object(tree.core(), *key, ModelRegistry::window, |window| BString::from(window.name()))
                }
                _ => continue,
            };
            format_name.extend_from_slice(b"_name");
            tree.add_owned(&format_name, object_name);
        }
    }

    pub(crate) fn log_bytes(&self, core: &CoreState) -> Vec<u8> {
        build_bytes(|out| {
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
                    item.value
                        .append_bytes(core, out);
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

    use crate::app::server_client::test_support::register_test_client;
    use crate::format::{FormatFlags, FormatTag};
    use crate::mux::session::fixtures::register_session;

    use super::*;

    mod find_state_indices {
        use super::*;

        /// Given no linked window, when publishing a target, then default zero and explicit indices remain visible.
        #[test]
        fn index_fallback_distinguishes_default_zero_explicit_and_unset() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let default = FindState::default();
            let mut explicit = default;
            explicit.set_index(Some(7));
            let mut cleared = default;
            cleared.clear(FindFlags::empty());

            for (state, expected) in [(default, Some(0)), (explicit, Some(7)), (cleared, None)] {
                let mut payload = NotificationData::new();

                // When
                payload.add_find_state_items(&core, &state);

                // Then
                assert_eq!(int(&payload, b"window_index"), expected, "payload changed the index fallback");
            }
        }
    }

    mod byte_rendering {
        use super::*;

        /// Given raw and scalar values, when logged, visited and published as formats,
        /// then each consumer gets the same bytes while public views omit internal items.
        #[test]
        fn public_views_and_logging_share_value_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut payload = NotificationData::new();
            payload.set(b"_private", b"hidden");
            payload.set(b"empty", b"");
            payload.set_int(b"integer", -7);
            payload.set(b"raw", b"\xff\0ignored");
            payload.set_time(b"time", -9);
            payload.set_uint(b"unsigned", 11);
            let mut tree = FormatTree::new_no_jobs(&core, None, None, FormatTag::None, FormatFlags::empty());
            let mut values = Vec::new();

            // When
            payload.visit_public(&core, |name, value| values.push((name.to_owned(), value.to_vec())));
            payload.add_formats(&mut tree, b"event_");
            let expanded = tree.expand(
                b"#{event_empty}|#{event_integer}|#{event_raw}|#{event_time}|#{event_unsigned}|#{event__private}",
            );

            // Then
            assert_eq!(expanded, b"|-7|\xff|-9|11|");
            assert_eq!(
                payload.log_bytes(&core),
                b"_private=hidden, empty=, integer=-7, raw=\xff, time=-9, unsigned=11"
            );
            assert_eq!(
                values,
                [
                    (BString::from(b"empty"), b"".to_vec()),
                    (BString::from(b"integer"), b"-7".to_vec()),
                    (BString::from(b"raw"), b"\xff".to_vec()),
                    (BString::from(b"time"), b"-9".to_vec()),
                    (BString::from(b"unsigned"), b"11".to_vec()),
                ]
            );
        }
    }

    /// Typed readers for looking inside a payload; consumers walk it instead.
    fn printed(payload: &NotificationData, core: &CoreState, name: &[u8]) -> Option<Vec<u8>> {
        payload
            .value(name)
            .map(|value| value.to_bytes(core))
    }

    fn time(payload: &NotificationData, name: &[u8]) -> Option<i64> {
        match payload.value(name) {
            Some(PayloadValue::Time(value)) => Some(*value),
            _ => None,
        }
    }

    fn int(payload: &NotificationData, name: &[u8]) -> Option<i32> {
        match payload.value(name) {
            Some(PayloadValue::Int(value)) => Some(*value),
            _ => None,
        }
    }

    fn uint(payload: &NotificationData, name: &[u8]) -> Option<u32> {
        match payload.value(name) {
            Some(PayloadValue::Uint(value)) => Some(*value),
            _ => None,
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

    fn client_reference_count(core: &CoreState, client: ClientKey) -> usize {
        core.with_registry(|registry| registry.client_pins(client))
            .expect("test client disappeared")
    }

    fn test_pane(core: &CoreState, id: u32, references: usize) -> PaneKey {
        crate::config::options::test_support::install_non_command_defaults(core);
        let window = core
            .windows()
            .create_window(1, 1, 0, 0);
        let mut previous = None;
        let key = loop {
            let key = core
                .panes()
                .add(window, previous, 0, Default::default());
            let actual = core.with_registry(|registry| {
                registry
                    .pane(key)
                    .unwrap()
                    .id()
                    .get()
            });
            assert!(actual <= id, "pane identity {id} was already allocated: {actual}");
            if actual == id {
                break key;
            }
            previous = Some(key);
        };
        core.with_registry_mut(|registry| {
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
                    .key(),
                Some(key)
            );
            key
        })
    }

    fn test_client(core: &CoreState, name: &[u8], references: usize) -> ClientKey {
        let key = register_test_client(core, name);
        core.with_registry_mut(|registry| {
            for _ in 1..references {
                registry
                    .pin_client(key)
                    .expect("failed to pin test client");
            }
        });
        key
    }

    /// What a named item prints as. The payload hands the value over, so it is
    /// released by going out of scope here rather than by a free the caller owes.
    fn printed_bytes(core: &CoreState, payload: &NotificationData, name: &[u8]) -> Vec<u8> {
        printed(payload, core, name).expect("the payload has an item under this name")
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

        /// Given growing raw-byte items, when a string is replaced, then sorted names and C-string truncation survive.
        #[test]
        fn growing_items_keep_names_and_replaced_string_bytes() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let mut data = NotificationData::new();
            for index in (0..128).rev() {
                let mut name = format!("item-{index:03}").into_bytes();
                name.push(0xff);
                data.set(&name, b"old");
            }
            let replacement = [0xfe; 4096];

            // When
            data.set(b"item-064\xff\0ignored", replacement);
            data.set(b"item-000\xff", b"new-\xff\0ignored");

            // Then
            assert_eq!(
                data.get(b"item-064\xff")
                    .unwrap(),
                replacement.as_slice()
            );
            assert_eq!(
                data.get(b"item-000\xff")
                    .unwrap(),
                b"new-\xff"
            );
            let values = visited(&core, &data);
            assert_eq!(values.len(), 128);
            assert_eq!(values[0].0, b"item-000\xff");
            assert_eq!(values[127].0, b"item-127\xff");
        }

        /// Given named retained objects, when exposed as formats, then IDs and non-UTF-8 names stay separate.
        #[test]
        fn object_formats_keep_ids_and_raw_session_window_names() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = register_session(&core, 43, b"session-\xff", 3);
            let mut window = crate::mux::window::test_support::window(&core, crate::geometry::Size::default());
            window.rename(BString::from(b"window-\xfe"));
            let window = core.with_registry_mut(|registry| {
                crate::mux::window::WindowRegistryMut::new(registry).create_window(Box::new(window))
            });
            let pane = test_pane(&core, 17, 3);
            let mut data = NotificationData::new();
            data.set_session_key(&core, b"session", session);
            data.set_window_key(&core, b"window", window);
            data.set_pane_key(&core, b"pane", pane);
            let mut tree = FormatTree::new_no_jobs(&core, None, None, FormatTag::None, FormatFlags::empty());

            // When
            data.add_formats(&mut tree, b"hook_");
            let result = tree
                .expand(b"#{hook_session}|#{hook_session_name}|#{hook_window}|#{hook_window_name}|#{hook_pane}");

            // Then
            assert_eq!(result, b"$43|session-\xff|@0|window-\xfe|%17", "{result:?}");
        }

        /// Given a raw-byte client name, when captured in a notification, then printing retains its pin and bytes.
        #[test]
        fn client_payload_preserves_raw_name_and_releases_its_pin() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = test_client(&core, b"client\xff", 3);

            // When
            let data = NotificationData::for_client(&core, client);

            // Then
            assert_eq!(printed_bytes(&core, &data, b"client"), b"client\xff");
            assert_eq!(core.with_registry(|registry| registry.client_pins(client)), Some(4));
            drop(data);
            assert_eq!(core.with_registry(|registry| registry.client_pins(client)), Some(3));
        }

        /// Given an existing target pin, when the target becomes empty, then only that pin is released.
        #[test]
        fn clearing_the_target_releases_its_pin_but_keeps_public_items() {
            // Given
            let core = crate::app::core::test_support::shared_core();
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
            let core = crate::app::core::test_support::test_core();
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
            crate::config::options::test_support::install_non_command_defaults(core);
            let window = core
                .windows()
                .create_window(1, 1, 0, 0);
            let key = core
                .panes()
                .add(window, None, 0, Default::default());
            core.with_registry_mut(|registry| {
                let pane = registry
                    .pane_mut(key)
                    .unwrap();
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
            let core = crate::app::core::test_support::shared_core();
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
                let mut driver =
                    crate::app::driver::RoleDriver::start(crate::app::core::test_support::test_core()).unwrap();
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
        let core = crate::app::core::test_support::shared_core();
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
        payload.set_queue_item(crate::command::cmd_queue::test_support::completed_item());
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
        assert_eq!(time(payload, b"middle"), Some(i64::MIN));
        assert_eq!(int(payload, b"a"), Some(i32::MIN));
        assert_eq!(uint(payload, b"z"), Some(u32::MAX));
        assert_eq!(printed_bytes(&core, payload, b"raw"), &raw[..2]);
        assert_eq!(
            printed(payload, &core, b"raw")
                .as_ref()
                .map(|value| value
                    .as_slice()
                    .as_bstr()),
            Some(raw[..2].as_bstr())
        );
        assert_eq!(printed_bytes(&core, payload, b"empty"), b"");
        assert!(
            printed(payload, &core, b"absent").is_none(),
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

        assert_eq!(int(payload, b"name"), Some(3));
        assert_eq!(int(payload, b"name_long"), Some(4));
        assert_eq!(int(payload, b"nam"), None, "a prefix of a name must not find that name");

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
        assert_eq!(int(payload, b"_internal"), Some(3));

        drop(ep);
    }

    /// Replacing an item under a name it already has leaves one value behind and
    /// releases the one it displaced, once, for every variant that owns something.
    #[test]
    fn payload_replacement_keeps_one_value_and_releases_the_displaced_one() {
        // Given
        let core = crate::app::core::test_support::shared_core();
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
        assert_eq!(int(&payload, b"value"), Some(9));
        assert_eq!(payload.session_key(b"session"), Some(new_session));
        assert_eq!(payload.pane_key(b"pane"), Some(new_pane));
        assert_eq!(payload.client_key(b"client"), Some(new_client));

        assert_eq!(session_reference_count(&core, old_session), 5, "displaced session kept a reference");
        assert_eq!(pane_reference_count(&core, old_pane), 5, "displaced pane kept a reference");
        assert_eq!(client_reference_count(&core, old_client), 5, "displaced client kept a reference");
        assert_eq!(session_reference_count(&core, new_session), 6);
        assert_eq!(pane_reference_count(&core, new_pane), 6);
        assert_eq!(client_reference_count(&core, new_client), 6);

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
        assert_eq!(client_reference_count(&core, new_client), 5);
    }

    /// Freeing a payload releases every object reference it took, once each.
    #[test]
    fn freeing_a_payload_releases_every_reference_exactly_once() {
        // Given
        let core = crate::app::core::test_support::shared_core();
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
                client_reference_count(&core, client)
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
                client_reference_count(&core, client)
            ),
            (4, 4, 4)
        );
    }
}
