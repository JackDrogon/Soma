//! Owned notification data with retained registry keys rather than object pointers.

use std::borrow::Cow;

use bstr::{BStr, BString, ByteSlice};
use soma_client::client_state::ClientState;
use soma_client::queue_admission::QueueAdmission;
use soma_format::format_tree::FormatTree;
use soma_kernel::error::bytes::{ByteWriter, build_bytes};
use soma_kernel::model_key::{ClientKey, HookMonitorKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_kernel::queue_item::QueueItemId;
use soma_kernel::target::ResolvedTarget;
use soma_mux::model_registry::ModelRegistry;
use soma_mux::mux_borrow::MuxBorrow;
use soma_mux::target_navigator::SessionChoice;
use soma_mux::window::win_link::WinLink;
use soma_text::c_string::c_string_bytes;

use crate::events_borrow::EventsBorrow;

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
    pub(crate) fn reserve_items(&mut self, count: usize) {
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
            soma_platform::fatalx!("event client is not registered");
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
            soma_platform::fatalx!("event session is not registered");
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
            soma_platform::fatalx!("event window is not registered");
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
            soma_platform::fatalx!("event pane is not registered");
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
    pub(crate) fn set_hook_monitor(&mut self, key: HookMonitorKey) {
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
    pub(crate) fn hook_monitor(&self) -> Option<HookMonitorKey> {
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
    pub fn add_formats(&self, core: EventsBorrow<'_>, tree: &mut FormatTree<'_>, prefix: &[u8]) {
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

#[cfg(test)]
mod tests {
    //! What a payload keeps and what it replaces.
    //!
    //! Session and pane variants use registry-owned fixtures; releasing their
    //! known pins proves a payload does not retain them.

    use bstr::{BString, ByteSlice};
    use soma_client::client_view::ClientView;
    use soma_format::format_tree::FormatFlags;
    use soma_format::jobs::cache_identity::FormatTag;
    use soma_kernel::geometry::Size;
    use soma_kernel::model_key::SessionKey;
    use soma_mux::mux_borrow::MuxBorrow;
    use soma_mux::session::sessions::Sessions;
    use soma_mux::window::panes::Panes;
    use soma_mux::window::windows::Windows;

    use super::{ClientKey, FormatTree, NotificationData, PaneKey, PayloadValue, ResolvedTarget};
    use crate::events_borrow::EventsBorrow;
    use crate::monitor::test_fixtures::visited;
    use crate::test_fixtures::{EventsFixture, install_non_command_defaults, register_session};

    /// Saved identities are tried in order, and rebinding an index cannot resurrect its old window.
    #[test]
    fn target_recovery_prefers_pane_then_saved_link_and_rejects_a_rebound_index() {
        use soma_mux::session::session::SessionTime;

        let fixture = EventsFixture::new();
        let mux = fixture
            .borrow()
            .mux();
        install_non_command_defaults(mux.globals());
        let saved = fixture.session(b"saved");
        let recent = fixture.session(b"recent");
        let sessions = Sessions::new(mux);
        sessions.update_activity(saved, Some(SessionTime::from_second(1).unwrap()));
        sessions.update_activity(recent, Some(SessionTime::from_second(2).unwrap()));
        let saved_link = fixture.link_window(saved, 3, b"saved-window");
        let other_link = fixture.link_window(saved, 7, b"other-window");
        let recent_link = fixture.link_window(recent, 0, b"recent-window");
        sessions.commit_current(saved, Some(saved_link));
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
        fixture.rebind_window(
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

    /// Every payload shape resolves its named objects while the registry's dispatch cursor is active.
    #[test]
    fn dispatch_sees_every_named_object_registered() {
        use crate::event_registry::SinkKind;
        use crate::events::Events;
        use crate::payload::notification::Notification;

        let fixture = EventsFixture::new();
        let events = fixture.borrow();
        let mux = events.mux();
        install_non_command_defaults(mux.globals());
        let session = fixture.session(b"witness");
        let links = [fixture.link_window(session, 0, b"first"), fixture.link_window(session, 1, b"second")];
        let windows = links.map(|link| {
            mux.with_registry(|models| {
                models
                    .winlink(link)
                    .unwrap()
                    .window_key()
                    .unwrap()
            })
        });
        let mut panes = Vec::new();
        for window in windows {
            panes.push(mux.with_registry(|models| {
                models
                    .window(window)
                    .unwrap()
                    .active_key()
                    .unwrap()
            }));
            for _ in 0..2 {
                panes.push(fixture.add_pane(window, None));
            }
        }
        let client = fixture.client(b"client");
        events
            .clients()
            .with_registry_and_clients_mut(|models, clients| {
                clients
                    .client_mut(client)
                    .unwrap()
                    .set_session(models.session(session));
            });
        let sinks = Events::new(events.dispatch());
        sinks.add_sink(b"witness", SinkKind::HookEvent);
        let mut observed = 0;
        for shape in 0..5 {
            let data = match shape {
                0 => NotificationData::for_client(
                    events,
                    client,
                    ClientView::new(events.clients(), client).notification_target(),
                ),
                1 => NotificationData::for_session(mux, session),
                2 => NotificationData::for_window(mux, windows[1]),
                3 => NotificationData::for_pane_key(mux, panes[4]),
                _ => NotificationData::for_winlink_key(mux, links[0]),
            };
            let mut notification = Notification::custom(b"witness", data);
            notification.prepare();
            let mut dispatch = sinks.begin();
            while let Some(kind) = sinks.next(&mut dispatch, notification.name()) {
                assert!(matches!(kind, SinkKind::HookEvent));
                let data = notification.data();
                if let Some(client) = data.client_key(b"client") {
                    assert!(
                        events
                            .clients()
                            .with_clients(|clients| clients
                                .client(client)
                                .is_some())
                    );
                }
                let mut target = ResolvedTarget::ZEROED;
                assert!(data.get_target(mux, &mut target));
                mux.with_registry(|registry| {
                    if let Some(session) = data
                        .session_key(b"session")
                        .or(target.session)
                    {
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
                        assert!(
                            !registry
                                .window_storage(window)
                                .unwrap()
                                .destroyed()
                        );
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
                let _ = data.log_bytes(events);
                for field in data.public_fields() {
                    let _ = field.render(events);
                }
                observed += 1;
            }
            sinks.finish();
        }
        assert_eq!(observed, 5);
    }

    mod find_state_indices {
        use super::{EventsFixture, NotificationData, ResolvedTarget, int};

        /// Given no linked window, when publishing a target, then default zero and explicit indices remain visible.
        #[test]
        fn index_fallback_distinguishes_default_zero_explicit_and_unset() {
            // Given
            let fixture = EventsFixture::new();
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
                payload.add_target_items(
                    fixture
                        .borrow()
                        .mux(),
                    state,
                );

                // Then
                assert_eq!(int(&payload, b"window_index"), expected, "payload changed the index fallback");
            }
        }
    }

    mod byte_rendering {
        use super::{BString, EventsFixture, FormatFlags, FormatTag, FormatTree, NotificationData};

        /// Given raw and scalar values, when logged, visited and published as formats,
        /// then each consumer gets the same bytes while public views omit internal items.
        #[test]
        fn public_views_and_logging_share_value_bytes() {
            // Given
            let fixture = EventsFixture::new();
            let mut payload = NotificationData::new();
            payload.set(b"_private", b"hidden");
            payload.set(b"empty", b"");
            payload.set_int(b"integer", -7);
            payload.set(b"raw", b"\xff\0ignored");
            payload.set_time(b"time", -9);
            payload.set_uint(b"unsigned", 11);
            let mut tree = FormatTree::new_no_jobs(
                fixture
                    .borrow()
                    .formats(),
                None,
                None,
                FormatTag::None,
                FormatFlags::empty(),
            );
            let mut values = Vec::new();

            // When
            for field in payload.public_fields() {
                values.push((
                    field
                        .name()
                        .to_owned(),
                    field
                        .render(fixture.borrow())
                        .into_owned(),
                ));
            }
            payload.add_formats(fixture.borrow(), &mut tree, b"event_");
            let expanded = tree.expand(
                b"#{event_empty}|#{event_integer}|#{event_raw}|#{event_time}|#{event_unsigned}|#{event__private}",
            );

            // Then
            assert_eq!(expanded, b"|-7|\xff|-9|11|");
            assert_eq!(
                payload.log_bytes(fixture.borrow()),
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
    fn printed(payload: &NotificationData, events: EventsBorrow<'_>, name: &[u8]) -> Option<Vec<u8>> {
        payload
            .value(name)
            .map(|value| value.to_bytes(events))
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

    /// A production-constructed pane holding only its lifetime reference.
    fn test_pane(fixture: &EventsFixture, id: u32) -> PaneKey {
        let mux = fixture
            .borrow()
            .mux();
        install_non_command_defaults(mux.globals());
        let window = fixture.window(Size {
            width: 1,
            height: 1,
        });
        let mut previous = None;
        let key = loop {
            let key = fixture.add_pane(window, previous);
            let actual = mux.with_registry(|registry| {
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
        mux.with_registry(|registry| {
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

    fn test_client(fixture: &EventsFixture, name: &[u8], references: usize) -> ClientKey {
        let key = fixture.client(name);
        let view = ClientView::new(
            fixture
                .borrow()
                .clients(),
            key,
        );
        for _ in 1..references {
            view.retain();
        }
        key
    }

    /// What a named item prints as. The payload hands the value over, so it is
    /// released by going out of scope here rather than by a free the caller owes.
    fn printed_bytes(events: EventsBorrow<'_>, payload: &NotificationData, name: &[u8]) -> Vec<u8> {
        printed(payload, events, name).expect("the payload has an item under this name")
    }

    /// Releases exactly the fixture's pins; payload-owned pins would prevent storage reclamation.
    fn assert_session_reclaimed(mux: MuxBorrow<'_>, session: SessionKey, fixture_pins: usize) {
        let sessions = Sessions::new(mux);
        for _ in 0..fixture_pins {
            sessions.unpin(session, b"fixture");
        }
        assert!(
            sessions
                .take_reclaimable_session(session)
                .is_some(),
            "payload retained the session"
        );
    }

    mod constructors {
        use soma_kernel::geometry::Size;

        use super::{
            BString, EventsFixture, FormatFlags, FormatTag, FormatTree, NotificationData, ResolvedTarget,
            assert_session_reclaimed, install_non_command_defaults, printed_bytes, register_session,
            test_client, test_pane, visited,
        };
        use crate::payload::notification::Notification;

        /// Given growing raw-byte items, when a string is replaced, then sorted names and C-string truncation survive.
        #[test]
        fn growing_items_keep_names_and_replaced_string_bytes() {
            // Given
            let fixture = EventsFixture::new();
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
            let values = visited(fixture.borrow(), &data);
            assert_eq!(values.len(), 128);
            assert_eq!(values[0].0, b"item-000\xff");
            assert_eq!(values[127].0, b"item-127\xff");
        }

        /// Given named retained objects, when exposed as formats, then IDs and non-UTF-8 names stay separate.
        #[test]
        fn object_formats_keep_ids_and_raw_session_window_names() {
            // Given
            let fixture = EventsFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let session = register_session(mux, 43, b"session-\xff", 3);
            install_non_command_defaults(mux.globals());
            let window = fixture.window(Size::default());
            mux.with_registry_mut(|registry| {
                registry
                    .window_mut(window)
                    .unwrap()
                    .rename(BString::from(b"window-\xfe"));
            });
            let pane = test_pane(&fixture, 17);
            let mut data = NotificationData::new();
            data.set_session_key(mux, b"session", session);
            data.set_window_key(mux, b"window", window);
            data.set_pane_key(mux, b"pane", pane);
            let mut tree = FormatTree::new_no_jobs(
                fixture
                    .borrow()
                    .formats(),
                None,
                None,
                FormatTag::None,
                FormatFlags::empty(),
            );

            // When
            data.add_formats(fixture.borrow(), &mut tree, b"hook_");
            let result = tree
                .expand(b"#{hook_session}|#{hook_session_name}|#{hook_window}|#{hook_window_name}|#{hook_pane}");

            // Then
            assert_eq!(result, b"$43|session-\xff|@0|window-\xfe|%17", "{result:?}");
        }

        /// Given a raw-byte client name, when captured in a notification, then printing keeps its bytes.
        #[test]
        fn client_payload_preserves_raw_name() {
            // Given
            let fixture = EventsFixture::new();
            let client = test_client(&fixture, b"client\xff", 3);

            // When
            let target = soma_client::client_view::ClientView::new(
                fixture
                    .borrow()
                    .clients(),
                client,
            )
            .notification_target();
            let data = NotificationData::for_client(fixture.borrow(), client, target);

            // Then
            assert_eq!(printed_bytes(fixture.borrow(), &data, b"client"), b"client\xff");
            assert_eq!(
                fixture
                    .borrow()
                    .clients()
                    .with_clients(|clients| clients.client_pins(client)),
                Some(3)
            );
        }

        /// Given a session target, when the target becomes empty, then public items are kept.
        #[test]
        fn clearing_the_target_keeps_public_items() {
            // Given
            let fixture = EventsFixture::new();
            let mux = fixture
                .borrow()
                .mux();
            let key = register_session(mux, 43, b"retained-\xff", 3);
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
            payload.set_target_keys(mux, ResolvedTarget::ZEROED);

            // Then
            assert_eq!(printed_bytes(fixture.borrow(), &payload, b"session"), b"$43");
            assert_session_reclaimed(mux, key, 3);
        }

        /// Given an unindexed retained session, when its close payload is built,
        /// then the session id is public and the payload takes no reference.
        #[test]
        fn closed_session_payload_keeps_the_id() {
            // Given
            let fixture = EventsFixture::new();
            let session = register_session(
                fixture
                    .borrow()
                    .mux(),
                42,
                b"closed-\xff",
                3,
            );

            // When
            let data = NotificationData::for_session(
                fixture
                    .borrow()
                    .mux(),
                session,
            );
            let mut notification = Notification::SessionClosed(data);
            notification.prepare();

            // Then
            assert_eq!(
                visited(fixture.borrow(), notification.data()),
                [
                    (BString::from(b"event"), b"session-closed".to_vec()),
                    (BString::from(b"session"), b"$42".to_vec()),
                ]
            );
            assert_session_reclaimed(
                fixture
                    .borrow()
                    .mux(),
                session,
                3,
            );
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
        use soma_queue::continuation::Continuation;
        use soma_queue::queue_item_batch::QueueItemBatch;

        let fixture = EventsFixture::new();
        let mut payload = NotificationData::new();
        let item = QueueItemBatch::continuation(b"payload", Continuation::EmptyCommand)
            .into_inner()
            .pop_front()
            .unwrap();
        payload.set_queue_item(item.id());
        assert_eq!(payload.log_bytes(fixture.borrow()), b"_cmdq_item=(nil)");
    }

    #[test]
    fn payload_printing_preserves_raw_empty_scalar_and_key_order_bytes() {
        let fixture = EventsFixture::new();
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
        assert_eq!(printed_bytes(fixture.borrow(), payload, b"raw"), &raw[..2]);
        assert_eq!(
            printed(payload, fixture.borrow(), b"raw")
                .as_ref()
                .map(|value| value
                    .as_slice()
                    .as_bstr()),
            Some(raw[..2].as_bstr())
        );
        assert_eq!(printed_bytes(fixture.borrow(), payload, b"empty"), b"");
        assert!(
            printed(payload, fixture.borrow(), b"absent").is_none(),
            "a missing item must stay distinguishable from one that prints as nothing"
        );
        assert_eq!(
            printed_bytes(fixture.borrow(), payload, b"middle"),
            i64::MIN
                .to_string()
                .as_bytes()
        );
        assert_eq!(
            printed_bytes(fixture.borrow(), payload, b"a"),
            i32::MIN
                .to_string()
                .as_bytes()
        );
        assert_eq!(
            printed_bytes(fixture.borrow(), payload, b"z"),
            u32::MAX
                .to_string()
                .as_bytes()
        );

        let names: Vec<BString> = visited(fixture.borrow(), payload)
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
        assert_eq!(ep.log_bytes(fixture.borrow()), expected_log);

        drop(ep);
    }

    /// The names a payload sorts by are raw bytes, which `strcmp` ordered as
    /// unsigned. A name is also kept whole: an item is found by every byte of it,
    /// not by a prefix.
    #[test]
    fn payload_orders_and_finds_names_by_raw_unsigned_bytes() {
        let fixture = EventsFixture::new();
        let mut ep = NotificationData::new();
        let payload = &mut *ep;

        for (index, name) in (0_i32..).zip([b"\x7f".as_slice(), b"\xff", b"\x01", b"name", b"name_long"]) {
            payload.set_int(name, index);
        }

        let names: Vec<BString> = visited(fixture.borrow(), payload)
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
        let fixture = EventsFixture::new();
        let mut ep = NotificationData::new();
        let payload = &mut *ep;
        payload.set(b"text\0ignored", b"kept\0dropped");

        assert_eq!(payload.get(b"text"), Some(b"kept".as_bstr()));
        assert_eq!(payload.get(b"text\0another"), Some(b"kept".as_bstr()));
        assert_eq!(printed_bytes(fixture.borrow(), payload, b"text"), b"kept");
        assert_eq!(payload.log_bytes(fixture.borrow()), b"text=kept");
        assert_eq!(visited(fixture.borrow(), payload), [(BString::from(b"text"), b"kept".to_vec())]);

        drop(ep);
    }

    /// Items whose name starts with `_` belong to the dispatcher, so a consumer
    /// walking the payload never sees them -- but naming one still finds it.
    #[test]
    fn payload_hides_internal_items_from_a_walk_but_not_from_a_lookup() {
        let fixture = EventsFixture::new();
        let mut ep = NotificationData::new();
        let payload = &mut *ep;

        payload.set_int(b"_internal", 3);
        payload.set_int(b"shown", 7);

        assert_eq!(visited(fixture.borrow(), payload), [(BString::from(b"shown"), b"7".to_vec())]);
        assert_eq!(int(payload, b"_internal"), Some(3));

        drop(ep);
    }

    /// Replacing an item under a name it already has leaves one value behind, for every variant.
    #[test]
    fn payload_replacement_keeps_one_value_without_object_references() {
        // Given
        let fixture = EventsFixture::new();
        let mux = fixture
            .borrow()
            .mux();
        let mut payload = NotificationData::new();
        let old_session = register_session(mux, 1, b"old-session", 5);
        let new_session = register_session(mux, 2, b"new-session", 5);
        let old_pane = test_pane(&fixture, 3);
        let new_pane = test_pane(&fixture, 4);
        let old_client = test_client(&fixture, b"old-client", 5);
        let new_client = test_client(&fixture, b"new-client", 5);

        payload.set(b"value", b"first");
        payload.set_session_key(mux, b"session", old_session);
        payload.set_pane_key(mux, b"pane", old_pane);
        payload.set_client_key(
            fixture
                .borrow()
                .clients()
                .clients(),
            b"client",
            old_client,
        );

        // When: a name keeps the last stored variant, even when a scalar displaces a string.
        payload.set_int(b"value", 9);
        payload.set_session_key(mux, b"session", new_session);
        payload.set_pane_key(mux, b"pane", new_pane);
        payload.set_client_key(
            fixture
                .borrow()
                .clients()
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

        assert_eq!(
            visited(fixture.borrow(), &payload),
            [
                (BString::from(b"client"), b"new-client".to_vec()),
                (BString::from(b"pane"), b"%4".to_vec()),
                (BString::from(b"session"), b"$2".to_vec()),
                (BString::from(b"value"), b"9".to_vec()),
            ]
        );

        // Naming or displacing objects must not retain them after the fixture releases its pins.
        for (session, pane, client) in [(old_session, old_pane, old_client), (new_session, new_pane, new_client)]
        {
            assert_session_reclaimed(mux, session, 5);
            let panes = Panes::new(mux);
            let window = mux.with_registry(|models| {
                let pane = models
                    .pane(pane)
                    .unwrap();
                pane.window_key()
                    .unwrap()
            });
            Windows::new(mux).remove_pane_order(window, pane);
            panes.detach_destroyed_pane(pane);
            panes.finish_pane_destroy(pane);
            assert!(
                panes
                    .take_reclaimable_pane(pane)
                    .is_some(),
                "payload retained the pane"
            );
            assert_eq!(
                fixture
                    .borrow()
                    .clients()
                    .with_clients(|clients| clients.client_pins(client)),
                Some(5)
            );
        }
    }
}
