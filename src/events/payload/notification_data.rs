//! Owned notification data with retained registry keys rather than object pointers.

use crate::client::client_state::ClientState;
use crate::client::queue_admission::QueueAdmission;
use crate::events::EventsBorrow;
use crate::format::FormatTree;
use crate::kernel::error::bytes::{ByteWriter, build_bytes};
use crate::kernel::model_key::{ClientKey, HookMonitorKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use crate::kernel::queue_item::QueueItemId;
use crate::kernel::target::ResolvedTarget;
use crate::mux::SessionChoice;
use crate::mux::window::WinLink;
use crate::mux::{ModelRegistry, MuxBorrow};
use crate::platform::bytes::c_string_bytes;
use bstr::{BStr, BString, ByteSlice};
use std::borrow::Cow;

/// One typed event's values and target identities.
///
/// The type is nameable outside this module so a consumer can hold a payload,
/// but its storage is not: items are reached by name or by a walk, never by
/// reading this struct.
/// Mirrors tmux's `struct event_payload`, except that objects are named by key only: a payload is
/// built and fired at once, and every object it names outlives that dispatch without the payload's
/// own reference, so the payload owns no model references and dropping it has no model effects.
pub struct NotificationData {
    /// Items in name order, which is the order every consumer reads them in.
    items: Vec<PayloadItem>,
    target: PayloadTarget,
}

/// Named owned value in the payload's byte-sorted item list, mirroring `struct event_payload_item`.
/// Replacement preserves name ordering.
struct PayloadItem {
    name: BString,
    value: PayloadValue,
}

/// One public payload field, with its value rendered only when the consumer reads it.
pub struct PublicField<'a> {
    item: &'a PayloadItem,
}

impl<'a> PublicField<'a> {
    /// Borrows the field's NUL-bounded byte name.
    pub fn name(&self) -> &'a BStr {
        self.item
            .name
            .as_bstr()
    }

    /// Borrows stored strings or resolves and renders an object or scalar at this read point.
    /// Rendered bytes end at the first NUL, as in `event_payload_item_print()` consumers.
    pub fn render(&self, core: EventsBorrow<'_>) -> Cow<'a, [u8]> {
        if let PayloadValue::String(value) = &self
            .item
            .value
        {
            return Cow::Borrowed(value.as_slice());
        }
        let mut printed = self
            .item
            .value
            .to_bytes(core);
        printed.truncate(c_string_bytes(&printed).len());
        Cow::Owned(printed)
    }
}

/// A payload item's value.
/// Replaces `event_payload_item`'s tagged union; object variants are registry keys read at read time.
/// Internal queue and hook-monitor identities are nonowning generation markers.
enum PayloadValue {
    String(BString),
    Time(i64),
    Int(i32),
    Uint(u32),
    Client(ClientKey),
    Session(SessionKey),
    Window(WindowKey),
    Pane(PaneKey),
    QueueItem(QueueItemId),
    HookMonitor(HookMonitorKey),
}

impl PayloadValue {
    /// Appends the bytes this value prints as.
    /// Object keys must be registered in the supplied core; object reads remain inside short registry borrows.
    /// Session, window and pane values use public ID sigils; internal values use diagnostic spellings.
    fn append_bytes(&self, core: EventsBorrow<'_>, out: &mut ByteWriter) {
        match self {
            Self::String(text) => out.bytes(text.as_slice()),
            Self::Time(time) => write!(out, "{time}"),
            Self::Int(number) => write!(out, "{number}"),
            Self::Uint(number) => write!(out, "{number}"),
            Self::Client(key) => {
                core.formats()
                    .with_clients(|clients| {
                        clients
                            .client(*key)
                            .map(|client| out.bytes(client.name()))
                            .expect("notification object disappeared")
                    });
            }
            // The id types already carry the `$`, `@` and `%` sigils a consumer reads them by.
            Self::Session(key) => {
                let id = read_object(core.mux(), *key, ModelRegistry::session, |session| session.id());
                write!(out, "{id}");
            }
            Self::Window(key) => {
                let id = read_object(core.mux(), *key, ModelRegistry::window, |window| window.id());
                write!(out, "{id}");
            }
            Self::Pane(key) => {
                let id = read_object(core.mux(), *key, ModelRegistry::pane, |pane| pane.id());
                write!(out, "{id}");
            }
            Self::QueueItem(id) => write!(out, "{id:?}"),
            Self::HookMonitor(key) => write!(out, "{key:?}"),
        }
    }

    /// Owns a rendered snapshot using this payload's root to resolve any object key.
    fn to_bytes(&self, core: EventsBorrow<'_>) -> Vec<u8> {
        build_bytes(|out| self.append_bytes(core, out))
    }
}

/// Reads a registered object's fields while the registry borrow is still active.
/// The key must belong to this core; readers must not re-enter the registry or invoke effectful callbacks.
fn read_object<K, T, R>(
    core: MuxBorrow<'_>,
    key: K,
    resolve: for<'a> fn(&'a ModelRegistry, K) -> Option<&'a T>,
    read: impl FnOnce(&T) -> R,
) -> R {
    core.with_registry(|registry| read(resolve(registry, key).expect("notification object disappeared")))
}

impl PayloadItem {
    /// Whether a consumer may see this item. A leading `_` marks the items a
    /// payload carries for the dispatcher itself, such as `_cmdq_item` and
    /// `_hooks_monitor`.
    pub(super) fn is_public(&self) -> bool {
        self.name
            .first()
            != Some(&b'_')
    }
}

/// Session, window and pane identities for reconstructing a notification's find target.
/// Mirrors `event_payload`'s target; the link index is sampled when the target is set.
#[derive(Default)]
struct PayloadTarget {
    session: Option<SessionKey>,
    window: Option<WindowKey>,
    pane: Option<PaneKey>,
    window_index: Option<i32>,
}

/// Reconstructs the retained-parts phase of `event_payload_get_target()` in the caller's model borrow.
/// A window index is usable only while its session is live and the link still names the retained window.
/// Copies partial identities without pinning or logging; returns session liveness, link and pane membership.
fn restore_payload_target(
    stored: &PayloadTarget,
    registry: &ModelRegistry,
    state: &mut ResolvedTarget,
) -> (bool, Option<WinLinkKey>, bool) {
    let session = stored.session;
    let window = stored.window;
    let pane = stored.pane;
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
    state.session = session
        .and_then(|key| registry.session(key))
        .and_then(|session| session.key());
    state.window = window
        .and_then(|key| registry.window(key))
        .and_then(|window| window.key());
    state.pane = pane
        .and_then(|key| registry.pane(key))
        .and_then(|pane| pane.key());
    state.winlink = winlink
        .and_then(|key| registry.winlink(key))
        .and_then(|link| link.key());
    let index = winlink
        .and_then(|key| registry.winlink(key))
        .map(|link| link.index());
    state.index = index;
    let pane_in_window = pane.is_some_and(|pane| {
        window
            .and_then(|key| registry.window(key))
            .is_some_and(|window| window.has_pane(pane))
    });
    (alive, winlink, pane_in_window)
}

impl NotificationData {
    /// Creates an empty notification payload.
    /// Port of `event_payload_create()`.
    pub fn new() -> Box<Self> {
        Box::new(Self {
            items: Vec::new(),
            target: PayloadTarget::default(),
        })
    }

    /// Builds `events_fire_client()`'s payload without firing it, retaining the caller-resolved find target.
    /// Publishes any resolved session, window, pane and link index as separate items.
    pub fn for_client(core: EventsBorrow<'_>, client: ClientKey, target: ResolvedTarget) -> Box<Self> {
        let mut data = Self::new();
        data.set_target_keys(core.mux(), target);
        data.set_client_key(
            core.clients()
                .clients(),
            b"client",
            client,
        );
        data.add_target_items(core.mux(), target);
        data
    }

    /// Builds `events_fire_session()`'s payload without dispatch, retaining the supplied session item.
    /// Only an alive session contributes a find target; a retained closed session may still be named.
    pub fn for_session(core: MuxBorrow<'_>, session: SessionKey) -> Box<Self> {
        let mut data = Self::new();
        if core.with_registry(|registry| {
            registry
                .session_records()
                .is_alive(session)
        }) {
            let state = core.with_registry(|registry| {
                registry
                    .targets()
                    .session_target(session)
            });
            data.set_target_keys(core, state);
        }
        data.set_session_key(core, b"session", session);
        data
    }

    /// Builds `events_fire_window()`'s payload without dispatch, retaining the registered window and find target.
    pub fn for_window(core: MuxBorrow<'_>, window: WindowKey) -> Box<Self> {
        let mut data = Self::new();
        let state = core
            .with_registry(|registry| {
                registry
                    .targets()
                    .window_target(window, SessionChoice::MostRecent)
            })
            .unwrap_or(ResolvedTarget::EMPTY);
        data.set_target_keys(core, state);
        data.set_window_key(core, b"window", window);
        data
    }

    /// Builds `events_fire_pane()`'s payload without dispatch, retaining the pane, its window and find target.
    /// The pane must remain registered and belong to a window during construction.
    pub fn for_pane_key(core: MuxBorrow<'_>, pane: PaneKey) -> Box<Self> {
        let mut data = Self::new();
        let state = core
            .with_registry(|registry| {
                registry
                    .targets()
                    .pane_target(pane, SessionChoice::MostRecent)
            })
            .unwrap_or(ResolvedTarget::EMPTY);
        data.set_target_keys(core, state);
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

    /// Builds `events_fire_winlink()`'s payload while the link, session and window are still registered.
    /// Snapshots the link index and active-pane target; the link itself is not named.
    pub fn for_winlink_key(core: MuxBorrow<'_>, key: WinLinkKey) -> Box<Self> {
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
            let state = ResolvedTarget {
                session: registry
                    .session(session)
                    .and_then(|session| session.key()),
                winlink: winlink.key(),
                window: window_object.key(),
                pane: window_object
                    .active_key()
                    .and_then(|key| registry.pane(key))
                    .and_then(|pane| pane.key()),
                index: None,
            };
            (state, session, window, winlink.index())
        });
        data.reserve_items(4);
        data.set_target_keys(core, state);
        data.set_session_key(core, b"session", session);
        data.set_window_key(core, b"window", window);
        data.set_int(b"window_index", window_index);
        data
    }

    /// Reserves capacity for at least `count` additional named items.
    pub(in crate::events) fn reserve_items(&mut self, count: usize) {
        self.items
            .reserve(count);
    }

    /// Replaces the event target with typed registry identities and the link index sampled now.
    /// Port of `event_payload_set_target()`; missing objects are omitted and link relationships
    /// fill missing session/window keys. The caller must not hold a mutable registry borrow.
    pub fn set_target_keys(&mut self, core: MuxBorrow<'_>, state: ResolvedTarget) {
        let (session, window, pane, window_index) = core.with_registry(|registry| {
            let winlink = state
                .winlink
                .and_then(|key| registry.winlink(key));
            let session = state
                .session
                .filter(|&key| {
                    registry
                        .session(key)
                        .is_some()
                });
            let window = state
                .window
                .filter(|&key| {
                    registry
                        .window_storage(key)
                        .is_some()
                });
            let pane = state
                .pane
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
        self.target = PayloadTarget {
            session,
            window,
            pane,
            window_index,
        };
    }

    /// Stores C-string bytes under `key`; both end at their first NUL.
    pub fn set(&mut self, key: &[u8], value: impl AsRef<[u8]>) {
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
    /// Returns `None` for a missing item or any nonstring value kind.
    pub fn get(&self, key: &[u8]) -> Option<&BStr> {
        match self.value(key) {
            Some(PayloadValue::String(value)) => Some(value.as_bstr()),
            _ => None,
        }
    }

    /// Replaces a NUL-bounded item with Unix seconds.
    pub(crate) fn set_time(&mut self, key: &[u8], value: i64) {
        self.set_value(key, PayloadValue::Time(value));
    }

    /// Stores a signed scalar, replacing any previous item under `key`.
    pub fn set_int(&mut self, key: &[u8], value: i32) {
        self.set_value(key, PayloadValue::Int(value));
    }

    /// Stores an unsigned scalar, replacing any previous item under `key`.
    pub fn set_uint(&mut self, key: &[u8], value: u32) {
        self.set_value(key, PayloadValue::Uint(value));
    }

    /// Names a registered client; an unregistered key is fatal.
    /// Port of `event_payload_set_client()`.
    pub fn set_client_key(&mut self, clients: &ClientState, name: &[u8], key: ClientKey) {
        clients.assert_registry_unborrowed();
        let registry = clients.registry();
        let missing = registry
            .borrow()
            .client(key)
            .is_none();
        if missing {
            crate::fatalx!("event client is not registered");
        }
        self.set_value(name, PayloadValue::Client(key));
    }

    /// The registry key of the client stored under `key`.
    pub fn client_key(&self, key: &[u8]) -> Option<ClientKey> {
        match self.value(key) {
            Some(PayloadValue::Client(client)) => Some(*client),
            _ => None,
        }
    }

    /// Names a stored session, including a closed one still held by its owners; unstored keys are fatal.
    /// Port of `event_payload_set_session()`.
    pub fn set_session_key(&mut self, core: MuxBorrow<'_>, name: &[u8], key: SessionKey) {
        if core.with_registry(|registry| {
            registry
                .session(key)
                .is_none()
        }) {
            crate::fatalx!("event session is not registered");
        }
        self.set_value(name, PayloadValue::Session(key));
    }

    /// The registry key of the session stored under `key`.
    pub fn session_key(&self, key: &[u8]) -> Option<SessionKey> {
        match self.value(key) {
            Some(PayloadValue::Session(session)) => Some(*session),
            _ => None,
        }
    }

    /// Names a stored window; an unstored key is fatal.
    /// Port of `event_payload_set_window()`.
    pub fn set_window_key(&mut self, core: MuxBorrow<'_>, name: &[u8], key: WindowKey) {
        if core.with_registry(|registry| {
            registry
                .window_storage(key)
                .is_none()
        }) {
            crate::fatalx!("event window is not registered");
        }
        self.set_value(name, PayloadValue::Window(key));
    }

    /// The registry key of the window stored under `key`.
    pub fn window_key(&self, key: &[u8]) -> Option<WindowKey> {
        match self.value(key) {
            Some(PayloadValue::Window(window)) => Some(*window),
            _ => None,
        }
    }

    /// Names a stored pane; an unstored key is fatal.
    /// Port of `event_payload_set_pane()`.
    pub fn set_pane_key(&mut self, core: MuxBorrow<'_>, name: &[u8], key: PaneKey) {
        if core.with_registry(|registry| {
            registry
                .pane(key)
                .is_none()
        }) {
            crate::fatalx!("event pane is not registered");
        }
        self.set_value(name, PayloadValue::Pane(key));
    }

    /// The registry key of the pane stored under `key`.
    pub fn pane_key(&self, key: &[u8]) -> Option<PaneKey> {
        match self.value(key) {
            Some(PayloadValue::Pane(pane)) => Some(*pane),
            _ => None,
        }
    }

    /// Records a non-owning hook registration generation in an item excluded from public payload walks.
    pub(in crate::events) fn set_hook_monitor(&mut self, key: HookMonitorKey) {
        self.set_value(b"_hooks_monitor", PayloadValue::HookMonitor(key));
    }

    /// Records a queue identity for hook dispatch without pinning the queue item; public walks omit it.
    pub fn set_queue_item(&mut self, item: QueueItemId) {
        self.set_value(b"_cmdq_item", PayloadValue::QueueItem(item));
    }

    /// Reads the internal queue origin, returning `None` when absent or replaced by another value kind.
    /// The identity may be stale; consumers must resolve it through the command queue.
    pub(crate) fn queue_item(&self) -> Option<QueueItemId> {
        match self.value(b"_cmdq_item") {
            Some(PayloadValue::QueueItem(id)) => Some(*id),
            _ => None,
        }
    }

    /// Reads the internal hook registration marker, returning `None` for an absent or differently typed item.
    pub(in crate::events) fn hook_monitor(&self) -> Option<HookMonitorKey> {
        match self.value(b"_hooks_monitor") {
            Some(PayloadValue::HookMonitor(key)) => Some(*key),
            _ => None,
        }
    }

    /// Traverses public fields in stored bytewise order, skipping underscore-prefixed names.
    /// Mirrors `event_payload_first()`/`event_payload_next()` without reading object values early.
    pub fn public_fields(&self) -> impl Iterator<Item = PublicField<'_>> {
        self.items
            .iter()
            .filter(|item| item.is_public())
            .map(|item| PublicField {
                item,
            })
    }

    /// Reconstructs the retained find target for a hook invocation.
    /// Port of `event_payload_get_target()`; tries the stored target, live pane/link relationships,
    /// session/window fallbacks, then the default target with the hook lookup's empty flags.
    /// Returns false only after clearing the state when no valid target can be reconstructed.
    pub(crate) fn get_target(&self, core: MuxBorrow<'_>, state: &mut ResolvedTarget) -> bool {
        // Step 1: reconstruct stored live relationships before trying progressively broader sources.
        let stored = &self.target;
        let session = stored.session;
        let window = stored.window;
        let pane = stored.pane;
        *state = ResolvedTarget::EMPTY;
        let (alive, winlink, pane_in_window) =
            core.with_registry(|registry| restore_payload_target(stored, registry, state));
        if core.with_registry(|registry| registry.target_is_live(state)) {
            return true;
        }
        // Step 2: pane/link sources precede session/window sources; validate after each derivation.
        if let (Some(winlink), Some(pane)) = (winlink, pane)
            && pane_in_window
        {
            *state = core.with_registry(|registry| {
                registry
                    .targets()
                    .winlink_pane_target(winlink, pane)
            });
            if core.with_registry(|registry| registry.target_is_live(state)) {
                return true;
            }
        }
        if let Some(pane) = pane {
            *state = core
                .with_registry(|registry| {
                    registry
                        .targets()
                        .pane_target(pane, SessionChoice::MostRecent)
                })
                .unwrap_or(ResolvedTarget::EMPTY);
            if core.with_registry(|registry| registry.target_is_live(state)) {
                return true;
            }
        }
        if let Some(winlink) = winlink {
            *state = core.with_registry(|registry| {
                registry
                    .targets()
                    .winlink_target(winlink)
            });
            if core.with_registry(|registry| registry.target_is_live(state)) {
                return true;
            }
        }
        // Step 3: broaden to the stored session only after pane/link candidates have failed.
        if Self::restore_session_target(core, state, session, window, alive) {
            return true;
        }
        // Step 4: use the default session last, clearing every part if no fallback exists.
        if let Some(target) = core.with_registry(|registry| {
            registry
                .targets()
                .default_target(SessionChoice::MostRecent)
        }) {
            *state = target;
            return true;
        }
        *state = ResolvedTarget::EMPTY;
        false
    }

    /// Tries the retained session/window, then session alone, validating each derivation independently.
    /// `alive` is the original session liveness sample; no new pins or callbacks occur here.
    fn restore_session_target(
        core: MuxBorrow<'_>,
        state: &mut ResolvedTarget,
        session: Option<SessionKey>,
        window: Option<WindowKey>,
        alive: bool,
    ) -> bool {
        if let (Some(session), Some(window)) = (session, window)
            && alive
        {
            *state = core
                .with_registry(|registry| {
                    registry
                        .targets()
                        .session_window_target(session, window)
                })
                .unwrap_or(ResolvedTarget::EMPTY);
            if core.with_registry(|registry| registry.target_is_live(state)) {
                return true;
            }
        }
        if let Some(session) = session
            && alive
        {
            *state = core.with_registry(|registry| {
                registry
                    .targets()
                    .session_target(session)
            });
            if core.with_registry(|registry| registry.target_is_live(state)) {
                return true;
            }
        }
        false
    }

    /// Publishes public items under one byte prefix.
    /// Port of `event_payload_add_formats()`; object values are snapshotted from this payload's root.
    /// Session and window items also publish `_name` companions; internal items remain hidden.
    pub fn add_formats(&self, core: EventsBorrow<'_>, tree: &mut FormatTree, prefix: &[u8]) {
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
                .to_bytes(core);
            tree.add_owned(&format_name, value.into());

            // A session or window is published by id, which does not carry the
            // name a user typed, so that goes beside it.
            let object_name = match &item.value {
                PayloadValue::Session(key) => read_object(core.mux(), *key, ModelRegistry::session, |session| {
                    BString::from(session.name())
                }),
                PayloadValue::Window(key) => {
                    read_object(core.mux(), *key, ModelRegistry::window, |window| BString::from(window.name()))
                }
                _ => continue,
            };
            format_name.extend_from_slice(b"_name");
            tree.add_owned(&format_name, object_name);
        }
    }

    /// Builds byte-sorted diagnostic `name=value` pairs, including internal dispatcher items.
    /// Mirrors `event_payload_log()`; a queue identity no longer waiting prints `(nil)`.
    /// Rendering does not itself write a log and requires the root owning any retained object keys.
    pub fn log_bytes(&self, core: EventsBorrow<'_>) -> Vec<u8> {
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
                    && !QueueAdmission::new(
                        core.clients()
                            .clients(),
                        core.queue(),
                    )
                    .is_current(*id)
                {
                    out.bytes(b"(nil)");
                } else {
                    item.value
                        .append_bytes(core, out);
                }
            }
        })
    }

    /// Publishes live objects resolved from a target snapshot as separate payload items.
    /// Copies a live link's index, falling back to an explicit state index when no link resolves.
    fn add_target_items(&mut self, core: MuxBorrow<'_>, state: ResolvedTarget) {
        let (session, window, pane, window_index) = core.with_registry(|registry| {
            (
                state
                    .session
                    .filter(|&key| {
                        registry
                            .session(key)
                            .is_some()
                    }),
                state
                    .window
                    .filter(|&key| {
                        registry
                            .window_storage(key)
                            .is_some()
                    }),
                state
                    .pane
                    .filter(|&key| {
                        registry
                            .pane(key)
                            .is_some()
                    }),
                state
                    .winlink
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
        if let Some(index) = window_index.or(state.index) {
            self.set_int(b"window_index", index);
        }
        if let Some(pane) = pane {
            self.set_pane_key(core, b"pane", pane);
        }
    }

    /// Stores `value` under `name`, replacing any previous value.
    fn set_value(&mut self, name: &[u8], value: PayloadValue) {
        let name = c_string_bytes(name);
        match self.item_slot(name) {
            Ok(slot) => self.items[slot].value = value,
            Err(slot) => self
                .items
                .insert(
                    slot,
                    PayloadItem {
                        name: name.into(),
                        value,
                    },
                ),
        }
    }

    /// The value stored under `name`, borrowed from the payload for as long as the
    /// caller holds it.
    fn value(&self, name: &[u8]) -> Option<&PayloadValue> {
        let slot = self
            .item_slot(name)
            .ok()?;
        Some(&self.items[slot].value)
    }

    /// Finds a NUL-bounded byte name in sorted items, or returns its insertion position in `Err`.
    /// Both positions refer only to the current payload list, not to a retained object identity.
    fn item_slot(&self, name: &[u8]) -> std::result::Result<usize, usize> {
        let name = c_string_bytes(name);
        self.items
            .binary_search_by(|item| {
                item.name
                    .as_slice()
                    .cmp(name)
            })
    }
}

#[cfg(test)]
mod tests {
    //! What a payload keeps and what it replaces.
    //!
    //! Session and pane variants use registry-owned fixtures, so their reference
    //! counts can be observed without standing up a session tree; a payload never
    //! changes them.

    use super::super::Notification;
    use crate::client::test_support::register_test_client;
    use crate::command::test_support::completed_item;
    use crate::events::monitor::test_support::visited;
    use crate::format::{FormatFlags, FormatTag};
    use crate::mux::session::fixtures::register_session;

    use super::{ClientKey, FormatTree, NotificationData, PaneKey, PayloadValue, ResolvedTarget, SessionKey};
    use crate::app::core::CoreState;
    use bstr::{BString, ByteSlice};

    mod target_recovery {
        use super::{NotificationData, ResolvedTarget};

        /// C restores a valid saved target, then pane/link, then session/window, session and default, rejecting a rebound index (events-payload.c:206-268).
        #[test]
        fn target_recovery_prefers_pane_then_saved_link_and_rejects_a_rebound_index() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let mux = core.mux_borrow();
            crate::command::test_support::initialize_options(&core);
            let saved = mux.with_registry_mut(|registry| {
                crate::command::test_support::insert_session(registry, b"saved", 0, 1)
            });
            let recent = mux.with_registry_mut(|registry| {
                crate::command::test_support::insert_session(registry, b"recent", 0, 2)
            });
            let saved_link = crate::command::test_support::link_window(&core, saved, 3, b"saved-window");
            let other_link = crate::command::test_support::link_window(&core, saved, 7, b"other-window");
            let recent_link = crate::command::test_support::link_window(&core, recent, 0, b"recent-window");
            let (full, other, fallback) = mux.with_registry(|registry| {
                (
                    registry
                        .targets()
                        .winlink_target(saved_link),
                    registry
                        .targets()
                        .winlink_target(other_link),
                    registry
                        .targets()
                        .winlink_target(recent_link),
                )
            });
            for (stored, expected_link, expected_pane) in [
                (full, saved_link, full.pane),
                (
                    ResolvedTarget {
                        pane: fallback.pane,
                        ..full
                    },
                    recent_link,
                    fallback.pane,
                ),
                (
                    ResolvedTarget {
                        pane: None,
                        ..full
                    },
                    saved_link,
                    full.pane,
                ),
                (
                    ResolvedTarget {
                        winlink: None,
                        pane: None,
                        window: other.window,
                        ..full
                    },
                    other_link,
                    other.pane,
                ),
                (
                    ResolvedTarget {
                        session: Some(saved),
                        ..ResolvedTarget::EMPTY
                    },
                    saved_link,
                    full.pane,
                ),
                (ResolvedTarget::EMPTY, recent_link, fallback.pane),
            ] {
                let mut payload = NotificationData::new();
                payload.set_target_keys(mux, stored);
                let mut restored = ResolvedTarget::ZEROED;
                assert!(payload.get_target(mux, &mut restored));
                assert_eq!((restored.winlink, restored.pane), (Some(expected_link), expected_pane));
            }

            let mut payload = NotificationData::new();
            payload.set_target_keys(mux, full);
            crate::server::window_lifecycle::set_link_window(
                core.server_borrow(),
                saved_link,
                other
                    .window
                    .unwrap(),
            );
            let mut restored = ResolvedTarget::ZEROED;
            assert!(payload.get_target(mux, &mut restored));
            assert_eq!(restored.window, other.window);
            assert_ne!(restored.window, full.window, "a reused index must not restore its old window identity");
            assert_eq!(restored.pane, other.pane);
        }
    }

    /// Production payloads are built and fired at once, and `fire` drops them before returning.
    /// These pin what that gives every reader: the named objects outlive dispatch on their own,
    /// and dispatch leaves no reference count different from before.
    mod dispatch_witnesses {
        use super::{ClientKey, CoreState, Notification, NotificationData, PaneKey, ResolvedTarget, SessionKey};
        use crate::events::{Events, probe};
        use crate::kernel::model_key::{WinLinkKey, WindowKey};
        use std::cell::{Cell, RefCell};
        use std::rc::Rc;

        /// A session holding two linked three-pane windows and an attached client.
        struct Model {
            session: SessionKey,
            links: [WinLinkKey; 2],
            windows: [WindowKey; 2],
            panes: Vec<PaneKey>,
            client: ClientKey,
        }

        fn model(core: &CoreState) -> Model {
            crate::command::test_support::initialize_options(core);
            let session = crate::server::session_lifecycle::create_session(
                core.server_borrow(),
                crate::mux::test_support::session_init(),
            );
            let links = [
                crate::command::test_support::link_window(core, session, 0, b"first"),
                crate::command::test_support::link_window(core, session, 1, b"second"),
            ];
            let windows = links.map(|link| {
                core.mux_borrow()
                    .with_registry(|registry| {
                        registry
                            .winlink(link)
                            .and_then(|link| link.window_key())
                            .unwrap()
                    })
            });
            let panes = core
                .mux_borrow()
                .with_registry(|registry| {
                    windows
                        .iter()
                        .flat_map(|&window| {
                            registry
                                .window(window)
                                .unwrap()
                                .panes()
                                .to_vec()
                        })
                        .collect()
                });
            let client =
                crate::client::test_support::register_test_client_with_session(core, b"client", session);
            Model {
                session,
                links,
                windows,
                panes,
                client,
            }
        }

        /// Session pins, window `(links, pins)`, pane pins and client pins.
        type Counts = (Option<usize>, Vec<(usize, usize)>, Vec<usize>, usize);

        /// Every reference count a payload over this model could touch.
        fn counts(core: &CoreState, model: &Model) -> Counts {
            core.mux_borrow()
                .with_registry(|registry| {
                    let windows = model
                        .windows
                        .iter()
                        .map(|&window| {
                            let usage = registry
                                .window_usage(window)
                                .unwrap();
                            (usage.links, usage.pins)
                        })
                        .collect();
                    let panes = model
                        .panes
                        .iter()
                        .map(|&pane| {
                            registry
                                .pane_pins(pane)
                                .unwrap()
                        })
                        .collect();
                    let client = core
                        .client_borrow()
                        .with_clients(|clients| clients.client_pins(model.client))
                        .unwrap();
                    (registry.session_pins(model.session), windows, panes, client)
                })
        }

        type Build = fn(&CoreState, &Model) -> Box<NotificationData>;

        /// The payload shapes production builds: client, session, window, pane and winlink events.
        /// Each is built only when fired, as production does.
        const PRODUCTION_PAYLOADS: [Build; 5] = [
            |core, model| {
                let target =
                    crate::client::ClientView::new(core.client_borrow(), model.client).notification_target();
                NotificationData::for_client(core.events_borrow(), model.client, target)
            },
            |core, model| NotificationData::for_session(core.mux_borrow(), model.session),
            |core, model| NotificationData::for_window(core.mux_borrow(), model.windows[1]),
            |core, model| NotificationData::for_pane_key(core.mux_borrow(), model.panes[4]),
            |core, model| NotificationData::for_winlink_key(core.mux_borrow(), model.links[0]),
        ];

        /// Asserts that every object the payload names, by item or by target, is registered and readable.
        fn assert_named_objects_registered(server: crate::server::ServerBorrow<'_>, data: &NotificationData) {
            let clients = server.clients();
            let mux = server.mux();
            if let Some(client) = data.client_key(b"client") {
                assert!(clients.with_clients(|clients| {
                    clients
                        .client(client)
                        .is_some()
                }));
            }
            let mut target = ResolvedTarget::ZEROED;
            assert!(data.get_target(mux, &mut target));
            mux.with_registry(|registry| {
                let session = data
                    .session_key(b"session")
                    .or(target.session);
                if let Some(session) = session {
                    assert!(
                        registry
                            .session(session)
                            .is_some()
                    );
                }
                for window in [data.window_key(b"window"), target.window]
                    .into_iter()
                    .flatten()
                {
                    let storage = registry
                        .window_storage(window)
                        .unwrap();
                    assert!(!storage.destroyed());
                }
                for pane in [data.pane_key(b"pane"), target.pane]
                    .into_iter()
                    .flatten()
                {
                    assert!(
                        registry
                            .pane(pane)
                            .is_some()
                    );
                }
            });
            // Every reader of object values resolves through the registry without panicking.
            let _ = data.log_bytes(
                server
                    .control()
                    .events(),
            );
            for field in data.public_fields() {
                let _ = field.render(
                    server
                        .control()
                        .events(),
                );
            }
        }

        /// C fires sinks before `event_payload_free`, and no sink destroys a model object (events.c:104-113).
        #[test]
        fn dispatch_sees_every_named_object_registered() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let model = model(&core);
            let seen = Rc::new(Cell::new(0));
            let observed = Rc::clone(&seen);
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(
                b"witness",
                probe::sink(move |context| {
                    assert_named_objects_registered(context.server(), context.data());
                    observed.set(observed.get() + 1);
                }),
            );

            for build in PRODUCTION_PAYLOADS {
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::custom(b"witness", build(&core, &model)),
                );
            }

            assert_eq!(seen.get(), 5);
        }

        /// A fired payload is never the last owner: every count returns to its pre-fire value.
        #[test]
        fn fire_returns_every_reference_count_to_its_pre_fire_value() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let model = model(&core);
            Events::new(
                core.events_borrow()
                    .dispatch(),
            )
            .add_sink(b"witness", probe::sink(|_| {}));
            let before = counts(&core, &model);

            for build in PRODUCTION_PAYLOADS {
                crate::server::event_dispatch::fire(
                    core.server_borrow(),
                    Notification::custom(b"witness", build(&core, &model)),
                );
                assert_eq!(counts(&core, &model), before);
            }
        }

        /// Killing a once-linked window announces the unlink, then the close, then destroys it
        /// (server-fn.c::server_kill_window; window.c::window_remove_ref).
        #[test]
        fn kill_window_unlinks_then_closes_then_destroys() {
            let runtime = crate::runtime::build_current_thread().unwrap();
            let _entered = runtime.enter();
            let core = crate::app::core::test_support::test_core();
            let model = model(&core);
            let killed = model.windows[1];
            let trace = Rc::new(RefCell::new(Vec::new()));
            for name in [b"window-unlinked".as_slice(), b"window-closed"] {
                let trace = Rc::clone(&trace);
                Events::new(
                    core.events_borrow()
                        .dispatch(),
                )
                .add_sink(
                    name,
                    probe::sink(move |context| {
                        let mux = context
                            .server()
                            .mux();
                        assert_eq!(
                            context
                                .data()
                                .window_key(b"window"),
                            Some(killed)
                        );
                        let destroyed = mux.with_registry(|registry| {
                            registry
                                .window_storage(killed)
                                .unwrap()
                                .destroyed()
                        });
                        trace
                            .borrow_mut()
                            .push((name, destroyed));
                    }),
                );
            }

            crate::server::ServerActions::new(core.server_borrow()).kill_window(killed, false);

            let expected: [(&[u8], bool); 2] = [(b"window-unlinked", false), (b"window-closed", false)];
            assert_eq!(*trace.borrow(), expected);
            let destroyed = core
                .mux_borrow()
                .with_registry(|registry| {
                    registry
                        .window_storage(killed)
                        .is_none_or(|window| window.destroyed())
                });
            assert!(destroyed);
        }
    }

    mod find_state_indices {
        use super::{NotificationData, ResolvedTarget, int};

        /// Given no linked window, when publishing a target, then default zero and explicit indices remain visible.
        #[test]
        fn index_fallback_distinguishes_default_zero_explicit_and_unset() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let default = ResolvedTarget::ZEROED;
            let explicit = ResolvedTarget {
                index: Some(7),
                ..default
            };
            let cleared = ResolvedTarget {
                index: None,
                ..default
            };

            for (state, expected) in [(default, Some(0)), (explicit, Some(7)), (cleared, None)] {
                let mut payload = NotificationData::new();

                // When
                payload.add_target_items(core.mux_borrow(), state);

                // Then
                assert_eq!(int(&payload, b"window_index"), expected, "payload changed the index fallback");
            }
        }
    }

    mod byte_rendering {
        use super::{BString, FormatFlags, FormatTag, FormatTree, NotificationData};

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
            let mut tree =
                FormatTree::new_no_jobs(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());
            let mut values = Vec::new();

            // When
            for field in payload.public_fields() {
                values.push((
                    field
                        .name()
                        .to_owned(),
                    field
                        .render(core.events_borrow())
                        .into_owned(),
                ));
            }
            payload.add_formats(core.events_borrow(), &mut tree, b"event_");
            let expanded = tree.expand(
                b"#{event_empty}|#{event_integer}|#{event_raw}|#{event_time}|#{event_unsigned}|#{event__private}",
            );

            // Then
            assert_eq!(expanded, b"|-7|\xff|-9|11|");
            assert_eq!(
                payload.log_bytes(core.events_borrow()),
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
            .map(|value| value.to_bytes(core.events_borrow()))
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
        core.mux_borrow()
            .with_registry(|registry| registry.pane_pins(pane))
            .expect("test pane disappeared")
    }

    fn session_reference_count(core: &CoreState, session: SessionKey) -> usize {
        core.mux_borrow()
            .with_registry(|registry| registry.session_pins(session))
            .expect("test session disappeared")
    }

    fn client_reference_count(core: &CoreState, client: ClientKey) -> usize {
        core.client_borrow()
            .with_clients(|clients| clients.client_pins(client))
            .expect("test client disappeared")
    }

    /// A production-constructed pane holding only its lifetime reference.
    fn test_pane(core: &CoreState, id: u32) -> PaneKey {
        crate::config::test_support::install_non_command_defaults(core);
        let window = crate::server::window_lifecycle::create_window(core.server_borrow(), 1, 1, 0, 0);
        let mut previous = None;
        let key = loop {
            let key = crate::server::pane_create::add_pane(
                core.server_borrow(),
                window,
                previous,
                0,
                Default::default(),
            );
            let actual = core
                .mux_borrow()
                .with_registry(|registry| {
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
        core.mux_borrow()
            .with_registry(|registry| {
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
        core.client_borrow()
            .with_clients_mut(|clients| {
                for _ in 1..references {
                    clients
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

    mod constructors {
        use super::{
            BString, FormatFlags, FormatTag, FormatTree, Notification, NotificationData, ResolvedTarget,
            printed_bytes, register_session, session_reference_count, test_client, test_pane, visited,
        };
        use crate::kernel::geometry::Size;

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
            let mux = core.mux_borrow();
            let session = register_session(&core, 43, b"session-\xff", 3);
            let mut window = crate::mux::window::test_support::window(&core, Size::default());
            window.rename(BString::from(b"window-\xfe"));
            let window = mux.with_registry_mut(|registry| {
                crate::mux::window::WindowRegistryMut::new(registry).create_window(Box::new(window))
            });
            let pane = test_pane(&core, 17);
            let mut data = NotificationData::new();
            data.set_session_key(mux, b"session", session);
            data.set_window_key(mux, b"window", window);
            data.set_pane_key(mux, b"pane", pane);
            let mut tree =
                FormatTree::new_no_jobs(core.format_borrow(), None, None, FormatTag::None, FormatFlags::empty());

            // When
            data.add_formats(core.events_borrow(), &mut tree, b"hook_");
            let result = tree
                .expand(b"#{hook_session}|#{hook_session_name}|#{hook_window}|#{hook_window_name}|#{hook_pane}");

            // Then
            assert_eq!(result, b"$43|session-\xff|@0|window-\xfe|%17", "{result:?}");
        }

        /// Given a raw-byte client name, when captured in a notification, then printing keeps its bytes.
        #[test]
        fn client_payload_preserves_raw_name() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let client = test_client(&core, b"client\xff", 3);

            // When
            let target = crate::client::ClientView::new(core.client_borrow(), client).notification_target();
            let data = NotificationData::for_client(core.events_borrow(), client, target);

            // Then
            assert_eq!(printed_bytes(&core, &data, b"client"), b"client\xff");
            assert_eq!(
                core.client_borrow()
                    .with_clients(|clients| clients.client_pins(client)),
                Some(3)
            );
        }

        /// Given a session target, when the target becomes empty, then public items are kept.
        #[test]
        fn clearing_the_target_keeps_public_items() {
            // Given
            let core = crate::app::core::test_support::shared_core();
            let mux = core.mux_borrow();
            let key = register_session(&core, 43, b"retained-\xff", 3);
            let target = mux.with_registry(|registry| ResolvedTarget {
                session: registry
                    .session(key)
                    .and_then(|session| session.key()),
                ..ResolvedTarget::ZEROED
            });
            let mut payload = NotificationData::new();
            payload.set_target_keys(mux, target);
            payload.set_session_key(mux, b"session", key);

            // When
            payload.set_target_keys(mux, super::super::ResolvedTarget::ZEROED);

            // Then
            assert_eq!(printed_bytes(&core, &payload, b"session"), b"$43");
            assert_eq!(mux.with_registry(|registry| registry.session_pins(key)), Some(3));
        }

        /// Given an unindexed retained session, when its close payload is built,
        /// then the session id is public and the payload takes no reference.
        #[test]
        fn closed_session_payload_keeps_the_id() {
            // Given
            let core = crate::app::core::test_support::test_core();
            let session = register_session(&core, 42, b"closed-\xff", 3);

            // When
            let data = NotificationData::for_session(core.mux_borrow(), session);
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
            assert_eq!(session_reference_count(&core, session), 3);
        }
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
        payload.set_queue_item(completed_item());
        assert_eq!(payload.log_bytes(core.events_borrow()), b"_cmdq_item=(nil)");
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
        for field in payload.public_fields() {
            byte_names.push(
                field
                    .name()
                    .to_owned(),
            );
        }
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
        assert_eq!(ep.log_bytes(core.events_borrow()), expected_log);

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
        assert_eq!(payload.log_bytes(core.events_borrow()), b"text=kept");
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

    /// Replacing an item under a name it already has leaves one value behind, for every variant.
    #[test]
    fn payload_replacement_keeps_one_value_without_object_references() {
        // Given
        let core = crate::app::core::test_support::shared_core();
        let mux = core.mux_borrow();
        let mut payload = NotificationData::new();
        let old_session = register_session(&core, 1, b"old-session", 5);
        let new_session = register_session(&core, 2, b"new-session", 5);
        let old_pane = test_pane(&core, 3);
        let new_pane = test_pane(&core, 4);
        let old_client = test_client(&core, b"old-client", 5);
        let new_client = test_client(&core, b"new-client", 5);

        payload.set(b"value", b"first");
        payload.set_session_key(mux, b"session", old_session);
        payload.set_pane_key(mux, b"pane", old_pane);
        payload.set_client_key(
            core.client_borrow()
                .clients(),
            b"client",
            old_client,
        );

        // When: a name keeps the last stored variant, even when a scalar displaces a string.
        payload.set_int(b"value", 9);
        payload.set_session_key(mux, b"session", new_session);
        payload.set_pane_key(mux, b"pane", new_pane);
        payload.set_client_key(
            core.client_borrow()
                .clients(),
            b"client",
            new_client,
        );

        // Then
        assert_eq!(payload.get(b"value"), None);
        assert_eq!(int(&payload, b"value"), Some(9));
        assert_eq!(payload.session_key(b"session"), Some(new_session));
        assert_eq!(payload.pane_key(b"pane"), Some(new_pane));
        assert_eq!(payload.client_key(b"client"), Some(new_client));

        // Naming an object, or displacing it, never changes its reference count.
        for (session, pane, client) in [(old_session, old_pane, old_client), (new_session, new_pane, new_client)]
        {
            assert_eq!(session_reference_count(&core, session), 5);
            // Panes hold only their lifetime reference; nothing else pins them.
            assert_eq!(pane_reference_count(&core, pane), 1);
            assert_eq!(client_reference_count(&core, client), 5);
        }

        assert_eq!(
            visited(&core, &payload),
            [
                (BString::from(b"client"), b"new-client".to_vec()),
                (BString::from(b"pane"), b"%4".to_vec()),
                (BString::from(b"session"), b"$2".to_vec()),
                (BString::from(b"value"), b"9".to_vec()),
            ]
        );
    }
}
