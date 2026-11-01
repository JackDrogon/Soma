//! Dynamic monitor target resolution, ordered scans and reentrant value reporting.
//!
//! Ports the checking and timer paths of tmux's `monitor.c`, using no-job defaults from `format.c`.
//! Each subscription is fetched separately so report delivery can change later subscriptions and targets.

use std::time::Duration;

use bstr::{BStr, BString, ByteSlice};
use soma_deadline::deadline_kind::DeadlineKind;
use soma_deadline::deadline_owner::DeadlineOwner;
use soma_format::format_borrow::FormatBorrow;
use soma_format::format_tree::{FormatFlags, FormatTree};
use soma_format::jobs::cache_identity::FormatTag;
use soma_kernel::model_key::{ClientKey, MonitorKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
use soma_kernel::mux_id::WindowId;
use soma_kernel::pane_id::PaneId;
use soma_mux::mux_borrow::MuxBorrow;
use soma_mux::session::sessions::Sessions;
use soma_platform::log_debug;
use soma_text::c_string::c_string_bytes;
use tokio::time::Instant;

use super::monitor_borrow::MonitorBorrow;
use super::monitor_item::{MonitorItem, MonitorObservation};
use super::monitor_set::{MonitorRecipient, MonitorSet};
use super::monitor_targets::{MonitorTargetKey, MonitorTargets};
use super::subscription::{MonitorNotifyFlags, MonitorSubscription, MonitorTargetKind};

/// A keyed monitor view; reports never retain a borrow of its registered set.
#[derive(Clone, Copy)]
pub struct MonitorRef<'a> {
    borrow: MonitorBorrow<'a>,
    key: MonitorKey,
}

/// Non-owning expansion identities resolved from the set's current client/session selection.
/// Valid only for the current check; callbacks require resolving the context again.
#[derive(Clone, Copy)]
struct MonitorContext {
    client: Option<ClientKey>,
    session: SessionKey,
}

/// Non-owning winlink snapshot, including the window and index used to identify observation history.
/// Resolved again within each subscription callback to reject links removed or moved by earlier callbacks.
#[derive(Clone, Copy)]
struct MonitorLink {
    key: WinLinkKey,
    window: WindowKey,
    index: u32,
}

/// Non-owning session/link/pane identities copied into a `monitor_change` report after expansion.
type MonitorReportTarget = (Option<SessionKey>, Option<WinLinkKey>, Option<PaneKey>);

/// Non-owning entity selection checked against its current link before format expansion.
#[derive(Clone, Copy)]
enum MonitorEntity {
    Pane(PaneKey),
    Window,
}

/// Owned report mirroring `struct monitor_change` with non-owning registry identities.
/// Current and previous bytes remain readable even if delivery removes its subscription or set.
pub struct MonitorChange {
    recipient: MonitorRecipient,
    name: BString,
    value: BString,
    last: Option<BString>,
    client: Option<ClientKey>,
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    pane: Option<PaneKey>,
}

impl MonitorChange {
    /// The consumer selected when the owning monitor set was registered.
    pub fn recipient(&self) -> MonitorRecipient {
        self.recipient
    }

    /// The event name for this report.
    pub fn name(&self) -> &BStr {
        self.name
            .as_bstr()
    }

    /// The current expanded value.
    pub fn value(&self) -> &BStr {
        self.value
            .as_bstr()
    }

    /// The previous expanded value, if this is not the first report.
    pub(crate) fn last(&self) -> Option<&BStr> {
        self.last
            .as_ref()
            .map(|last| {
                last.as_slice()
                    .as_bstr()
            })
    }

    /// The subscribed client identity, if this set belongs to a client.
    pub fn client_key(&self) -> Option<ClientKey> {
        self.client
    }

    /// The reported session identity.
    pub fn session_key(&self) -> Option<SessionKey> {
        self.session
    }

    /// The reported winlink identity.
    pub fn winlink_key(&self) -> Option<WinLinkKey> {
        self.winlink
    }

    /// The reported pane identity.
    pub fn pane_key(&self) -> Option<PaneKey> {
        self.pane
    }
}

impl<'a> MonitorRef<'a> {
    /// Borrows one registered monitor without keeping a registry borrow alive.
    pub const fn new(borrow: MonitorBorrow<'a>, key: MonitorKey) -> Self {
        Self {
            borrow,
            key,
        }
    }

    /// Port of `monitor_add()`: replaces a named subscription, resetting its history, then arms the next scan.
    /// Raw name/format bytes are copied up to NUL; a removed set is inert and an existing deadline keeps its rank.
    pub fn subscribe(
        self,
        name: &[u8],
        kind: MonitorTargetKind,
        id: i32,
        format: &[u8],
        flags: MonitorNotifyFlags,
    ) {
        let item = MonitorItem::new(c_string_bytes(name).into(), c_string_bytes(format).into(), kind, id, flags);
        if self
            .with(|monitor| {
                monitor
                    .items_mut()
                    .replace(item)
            })
            .is_some()
        {
            self.arm();
        }
    }

    /// Port of `monitor_remove()`: removes one NUL-terminated name and its history, ignoring missing names/sets.
    /// Disarms only when the registered set becomes empty; other subscriptions keep their statistics and timer.
    pub fn remove_subscription(self, name: &[u8]) {
        let empty = self.with(|monitor| {
            monitor
                .items_mut()
                .forget(c_string_bytes(name));
            monitor
                .items()
                .is_empty()
        });
        if empty == Some(true) {
            self.borrow
                .mux()
                .deadlines()
                .disarm(DeadlineOwner::Monitor(self.key), DeadlineKind::MonitorSubscriptions);
        }
    }

    /// Port of `monitor_destroy()`: removes the deadline before detaching storage.
    /// Releases subscriptions, the retained session and the owner outside the registry borrow, in that order.
    /// An already removed key is inert; releasing retained targets may re-enter the registry.
    pub fn remove(self) {
        self.borrow
            .mux()
            .deadlines()
            .remove_owner(DeadlineOwner::Monitor(self.key));
        // Releasing retained targets may re-enter the registry.
        let records = self
            .borrow
            .monitors()
            .registry();
        let owner = records
            .borrow_mut()
            .remove(self.key);
        let Some(mut owner) = owner else {
            return;
        };
        drop(
            owner
                .items_mut()
                .take_all(),
        );
        if let Some(session) = owner.session() {
            Sessions::new(
                self.borrow
                    .mux(),
            )
            .unpin(session, b"monitor_destroy");
        }
        drop(owner);
    }

    /// Port of `monitor_get_fire_count()`: returns zero after the subscription or set is removed.
    /// Names are compared as NUL-terminated byte strings.
    pub fn fire_count(self, name: &[u8]) -> u32 {
        self.with(|monitor| {
            monitor
                .items_mut()
                .find(c_string_bytes(name))
                .map_or(0, |item| item.fire_count())
        })
        .unwrap_or(0)
    }

    /// Port of `monitor_get_fire_time()`: returns the server time of the last report, or zero after removal.
    /// Names are compared as NUL-terminated byte strings.
    pub fn fire_time(self, name: &[u8]) -> i64 {
        self.with(|monitor| {
            monitor
                .items_mut()
                .find(c_string_bytes(name))
                .map_or(0, |item| item.fire_time())
        })
        .unwrap_or(0)
    }

    /// Port of `monitor_timer()`: rearms first, then checks session, explicit targets, all panes and all windows.
    /// Missing context/set state stops checking; delivery completes before the next report is requested.
    pub fn reports(self, now: i64) -> impl Iterator<Item = MonitorChange> + 'a {
        gen move {
            // Step 1: rearm before resolving the scan context or subscription scopes.
            log_debug!("monitor_timer: timer fired");
            self.arm();
            if self
                .context()
                .is_none()
            {
                return;
            }
            let kinds = self.with(|monitor| {
                let items = monitor.items();
                (
                    items.has_type(MonitorTargetKind::MONITOR_SESSION),
                    items.has_type(MonitorTargetKind::MONITOR_ALL_PANES),
                    items.has_type(MonitorTargetKind::MONITOR_ALL_WINDOWS),
                )
            });
            let Some((have_session, have_all_panes, have_all_windows)) = kinds else {
                return;
            };
            // Step 2: yield at each original report point; every iterator re-fetches state after delivery.
            if have_session {
                let sessions = self
                    .subscriptions(|kind| kind == MonitorTargetKind::MONITOR_SESSION)
                    .filter_map(move |item| self.check_session(&item, now));
                for change in sessions {
                    yield change;
                }
            }
            let explicit = self.subscriptions(|kind| {
                kind == MonitorTargetKind::MONITOR_PANE || kind == MonitorTargetKind::MONITOR_WINDOW
            });
            for item in explicit {
                for change in self.check_target(item, now) {
                    yield change;
                }
            }
            if have_all_panes {
                for change in self.check_all(MonitorTargetKind::MONITOR_ALL_PANES, now) {
                    yield change;
                }
            }
            if have_all_windows {
                for change in self.check_all(MonitorTargetKind::MONITOR_ALL_WINDOWS, now) {
                    yield change;
                }
            }
        }
    }

    /// Arms the one-second timer from `monitor_add()`/`monitor_timer()` only if not already armed.
    /// Removed sets are inert; the stable dispatch rank survives disarm/rearm. Requires an entered timer runtime.
    fn arm(self) {
        let deadlines = self
            .borrow
            .mux()
            .deadlines();
        let owner = DeadlineOwner::Monitor(self.key);
        if deadlines.is_armed(owner, DeadlineKind::MonitorSubscriptions) {
            return;
        }
        let Some(order) = self.with(|monitor| monitor.deadline_order()) else {
            return;
        };
        deadlines.arm(owner, DeadlineKind::MonitorSubscriptions, order, Instant::now() + Duration::from_secs(1));
    }

    /// Borrows this registered set for a non-reentrant state change; a stale key yields `None`.
    /// The closure must not invoke callbacks or release retained targets while the registry is borrowed.
    fn with<R>(self, use_monitor: impl FnOnce(&mut MonitorSet) -> R) -> Option<R> {
        let mut monitors = self
            .borrow
            .monitors()
            .registry()
            .borrow_mut();
        monitors
            .get_mut(self.key)
            .map(use_monitor)
    }

    /// Port of `monitor_get_session()`: follows a client, a retained session, or the first public session.
    /// Returns `None` if the set/client/session disappeared or the retained session is no longer public.
    fn context(self) -> Option<MonitorContext> {
        let mux = self
            .borrow
            .mux();
        let (client, retained_session) = self.with(|monitor| (monitor.client(), monitor.session()))?;
        let session = if let Some(client_key) = client {
            self.borrow
                .formats()
                .with_clients(|clients| {
                    clients
                        .client(client_key)?
                        .session_key()
                })?
        } else if let Some(session_key) = retained_session {
            session_key
        } else {
            mux.with_registry(|registry| registry.first_session_key())?
        };

        // A retained session can remain allocated after it stops being a public
        // session. C checked its id index here, so the keyed form does the same.
        mux.with_registry(|registry| {
            let stored = registry.session(session)?;
            (registry.session_key_by_id(stored.id()) == Some(session)).then_some(MonitorContext {
                client,
                session,
            })
        })
    }

    /// Copies only the next accepted subscription strictly after `name` in bytewise order.
    /// A removed set or exhausted walk yields `None`; callbacks can replace/register the next name.
    fn next_subscription(
        self,
        name: Option<&[u8]>,
        accepts: impl Fn(MonitorTargetKind) -> bool,
    ) -> Option<MonitorSubscription> {
        self.with(|monitor| {
            for item in monitor
                .items()
                .entries()
            {
                let follows = match name {
                    Some(name) => &item.name()[..] > name,
                    None => true,
                };
                if follows && accepts(item.r#type()) {
                    return Some(MonitorSubscription {
                        name: Clone::clone(item.name()),
                        format: Clone::clone(item.format()),
                        r#type: item.r#type(),
                        id: item.id(),
                    });
                }
            }
            None
        })?
    }

    /// Walks accepted subscriptions in name order without borrowing storage across a yield.
    /// Re-fetches after each report instead of snapshotting the whole set; set removal ends the walk.
    fn subscriptions(
        self,
        accepts: impl Fn(MonitorTargetKind) -> bool + 'a,
    ) -> impl Iterator<Item = MonitorSubscription> + 'a {
        gen move {
            let mut previous: Option<BString> = None;
            while let Some(item) = self.next_subscription(
                previous
                    .as_ref()
                    .map(|name| name.as_slice()),
                &accepts,
            ) {
                previous = Some(Clone::clone(&item.name));
                yield item;
            }
        }
    }

    /// Ports `monitor_check_value()`/`monitor_report()`: refreshes target history before policy filtering.
    /// Equal values, unrequested initial values and false TRUE_ONLY values do not fire, but changed values
    /// remain stored. Statistics and owned report bytes are committed before releasing the borrow and
    /// yielding to delivery, which may replace the subscription or destroy the set. Removed names are inert.
    fn check_value(
        self,
        name: &[u8],
        observation: MonitorObservation,
        target: MonitorReportTarget,
        value: BString,
        now: i64,
    ) -> Option<MonitorChange> {
        self.with(|set| {
            let recipient = set.recipient();
            let client = set.client();
            let item = set
                .items_mut()
                .find(name)?;
            let (current_value, previous_value) = item.check_value(name, observation, value, now)?;
            let (session, winlink, pane) = target;
            Some(MonitorChange {
                recipient,
                name: c_string_bytes(name).into(),
                value: Clone::clone(current_value),
                last: previous_value,
                client,
                session,
                winlink,
                pane,
            })
        })
        .flatten()
    }

    /// Copies a stored window's links in their existing order; missing window storage yields `None`.
    /// The identities do not pin links or hold a registry borrow across expansions/callbacks.
    fn window_links(self, window: WindowKey) -> Option<Vec<WinLinkKey>> {
        self.borrow
            .mux()
            .with_registry(|registry| {
                let window = registry.window_storage(window)?;
                Some(
                    window
                        .winlinks()
                        .to_vec(),
                )
            })
    }

    /// Resolves the public ID used by window history from retained storage; a missing window yields `None`.
    fn window_id(self, key: WindowKey) -> Option<u32> {
        self.borrow
            .mux()
            .with_registry(|registry| {
                let window = registry.window_storage(key)?;
                Some(
                    window
                        .id()
                        .get(),
                )
            })
    }

    /// Port of `monitor_check_session()`: resolves the current context, expands once, then checks its history.
    /// An unavailable context suppresses the check; reporting may re-enter monitoring.
    fn check_session(self, item: &MonitorSubscription, now: i64) -> Option<MonitorChange> {
        let context = self.context()?;
        let value = context.expand(
            self.borrow
                .formats(),
            None,
            None,
            &item.format,
        );
        self.check_value(
            &item.name,
            MonitorObservation::Session,
            (Some(context.session), None, None),
            value,
            now,
        )
    }

    /// Checks one linked entity as in `monitor_check_all_panes_one()`/`monitor_check_all_windows_one()`.
    /// A pane must still have a descriptor and belong to the link's window; missing entities are skipped.
    /// Expands once, then updates history/generation and reports after the registry borrow ends.
    fn check_item(
        self,
        item: &MonitorSubscription,
        context: MonitorContext,
        link: MonitorLink,
        entity: MonitorEntity,
        generation: Option<u32>,
        now: i64,
    ) -> Option<MonitorChange> {
        let (observation, pane) = match entity {
            MonitorEntity::Pane(pane) => {
                let (pane_id, pane_window) = live_pane(
                    self.borrow
                        .mux(),
                    pane,
                )?;
                if pane_window != link.window {
                    return None;
                }
                (
                    MonitorObservation::Pane(
                        MonitorTargetKey {
                            id: pane_id,
                            idx: link.index,
                        },
                        generation,
                    ),
                    Some(pane),
                )
            }
            MonitorEntity::Window => {
                let window_id = self.window_id(link.window)?;
                (
                    MonitorObservation::Window(
                        MonitorTargetKey {
                            id: window_id,
                            idx: link.index,
                        },
                        generation,
                    ),
                    None,
                )
            }
        };
        let value = context.expand(
            self.borrow
                .formats(),
            Some(link.key),
            pane,
            &item.format,
        );
        let target = (Some(context.session), Some(link.key), pane);
        self.check_value(&item.name, observation, target, value, now)
    }

    /// Ports `monitor_check_pane()`/`monitor_check_window()`: visits the explicit target window's links in order.
    /// Invalid/missing IDs are skipped; context and session membership are rechecked after each report.
    /// Neither form advances the sweep generation.
    fn check_target(self, item: MonitorSubscription, now: i64) -> impl Iterator<Item = MonitorChange> + 'a {
        gen move {
            // Step 1: resolve the target once, before any report can change it.
            let Some((window_key, entity)) = self.explicit_target(&item) else {
                return;
            };
            let Some(links) = self.window_links(window_key) else {
                return;
            };
            // Step 2: each link re-resolves context and membership after the previous delivery.
            let mux = self
                .borrow
                .mux();
            for link_key in links {
                let Some(context) = self.context() else {
                    return;
                };
                let Some(link) = MonitorLink::for_session(mux, link_key, context.session) else {
                    continue;
                };
                if let Some(change) = self.check_item(&item, context, link, entity, None, now) {
                    yield change;
                }
            }
        }
    }

    /// Resolves an explicit pane or window subscription to its current window and checked entity.
    /// A pane needs a live descriptor (`monitor_check_pane()`); a window only needs to exist.
    /// # Panics
    /// The subscription scope must be pane or window, as selected by the scan.
    fn explicit_target(self, item: &MonitorSubscription) -> Option<(WindowKey, MonitorEntity)> {
        if item.id < 0 {
            return None;
        }
        let mux = self
            .borrow
            .mux();
        let id = item.id as u32;
        match item.r#type {
            MonitorTargetKind::MONITOR_PANE => {
                let pane_key = mux.with_registry(|registry| registry.pane_key_by_id(PaneId::new(id)))?;
                let (_, window_key) = live_pane(mux, pane_key)?;
                Some((window_key, MonitorEntity::Pane(pane_key)))
            }
            MonitorTargetKind::MONITOR_WINDOW => {
                let window_key = mux.with_registry(|registry| registry.window_key_by_id(WindowId::new(id)))?;
                self.window_id(window_key)?;
                Some((window_key, MonitorEntity::Window))
            }
            _ => unreachable!(),
        }
    }

    /// Sweeps one all-target subscription after the complete scan, re-finding its current name after callbacks.
    /// Ports `monitor_sweep_all_panes()`/`monitor_sweep_all_windows()`; removed subscriptions/sets are inert.
    /// The subscription scope must be all-panes or all-windows.
    fn sweep(self, item: MonitorSubscription, generation: u32) {
        self.with(|monitor| {
            let items = monitor.items_mut();
            let Some(current) = items.find(&item.name) else {
                return;
            };
            match item.r#type {
                MonitorTargetKind::MONITOR_ALL_PANES => MonitorTargets::sweep(current.panes_mut(), generation),
                MonitorTargetKind::MONITOR_ALL_WINDOWS => {
                    MonitorTargets::sweep(current.windows_mut(), generation)
                }
                _ => unreachable!(),
            }
        });
    }

    /// Re-resolves context and link inside an all-target subscription callback before checking one entity.
    /// Earlier reports may remove the set or move the link; either makes this check inert, not the whole walk.
    fn check_current_item(
        self,
        item: &MonitorSubscription,
        link_key: WinLinkKey,
        entity: MonitorEntity,
        generation: u32,
        now: i64,
    ) -> Option<MonitorChange> {
        let context = self.context()?;
        let link = MonitorLink::for_session(
            self.borrow
                .mux(),
            link_key,
            context.session,
        )?;
        self.check_item(item, context, link, entity, Some(generation), now)
    }

    /// Ports `monitor_check_all_panes()`/`monitor_check_all_windows()` in link, pane, then subscription order.
    /// Resolves the initial session before advancing generation; re-resolves within each subscription callback.
    /// Only after every target check are stale observations swept from the current subscriptions.
    fn check_all(self, kind: MonitorTargetKind, now: i64) -> impl Iterator<Item = MonitorChange> + 'a {
        gen move {
            // Step 1: resolve the scan session before advancing its observation generation.
            let mux = self
                .borrow
                .mux();
            let Some(context) = self.context() else {
                return;
            };
            let Some(generation) = self.with(MonitorSet::next_generation) else {
                return;
            };
            let Some(links) = mux.with_registry(|registry| registry.session_winlink_keys(context.session))
            else {
                return;
            };
            for link_key in links {
                let Some(link) = MonitorLink::for_session(mux, link_key, context.session) else {
                    continue;
                };
                // Step 2: scan each link in pane/subscription order, rechecking identities after callbacks.
                for change in self.check_link(kind, link, generation, now) {
                    yield change;
                }
            }
            // Step 3: sweep only after every target has had a chance to mark this generation.
            for item in self.subscriptions(move |candidate| candidate == kind) {
                self.sweep(item, generation);
            }
        }
    }

    /// Checks one all-target link snapshot while re-resolving context inside each subscription callback.
    /// # Panics
    /// `kind` must be all-panes or all-windows, as selected by the scan dispatcher.
    fn check_link(
        self,
        kind: MonitorTargetKind,
        link: MonitorLink,
        generation: u32,
        now: i64,
    ) -> impl Iterator<Item = MonitorChange> + 'a {
        gen move {
            // Step 1: snapshot the link's entities: its window's panes, or the window itself.
            let Some(entities) = self.link_entities(kind, link) else {
                return;
            };
            // Step 2: entity-major, then subscription order; each check re-resolves after delivery.
            let link_key = link.key;
            for entity in entities {
                let changes = self
                    .subscriptions(move |candidate| candidate == kind)
                    .filter_map(move |item| self.check_current_item(&item, link_key, entity, generation, now));
                for change in changes {
                    yield change;
                }
            }
        }
    }

    /// The entities an all-target scan checks on one link, snapshot before its first report.
    /// A missing window yields `None` for all-panes, as in `monitor_check_all_panes()`.
    /// # Panics
    /// `kind` must be all-panes or all-windows, as selected by the scan dispatcher.
    fn link_entities(self, kind: MonitorTargetKind, link: MonitorLink) -> Option<Vec<MonitorEntity>> {
        match kind {
            MonitorTargetKind::MONITOR_ALL_PANES => {
                let panes = self
                    .borrow
                    .mux()
                    .with_registry(|registry| registry.window_pane_keys(link.window))?;
                Some(
                    panes
                        .into_iter()
                        .map(MonitorEntity::Pane)
                        .collect(),
                )
            }
            MonitorTargetKind::MONITOR_ALL_WINDOWS => Some(vec![MonitorEntity::Window]),
            _ => unreachable!(),
        }
    }
}

impl MonitorContext {
    /// Combines `monitor_create_formats()` and one `format_expand()` with jobs disabled.
    /// Filters vanished identities, ends the registry borrow, then applies defaults and expands raw bytes.
    /// Defaults may re-enter through mode callbacks; no tree or context is cached for a later check.
    fn expand(
        self,
        formats: FormatBorrow<'_>,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
        format: &[u8],
    ) -> BString {
        let (client, session, winlink, pane) = formats.with_registry_and_clients(|models, clients| {
            (
                self.client
                    .filter(|&key| {
                        clients
                            .client(key)
                            .is_some()
                    }),
                models
                    .session(self.session)
                    .and_then(|session| session.key()),
                winlink.filter(|&key| {
                    models
                        .winlink(key)
                        .is_some()
                }),
                pane.filter(|&key| {
                    models
                        .pane(key)
                        .is_some()
                }),
            )
        });
        let mut tree = FormatTree::new_no_jobs(formats, None, None, FormatTag::None, FormatFlags::NO_JOBS);
        tree.defaults_by_key(client, session, winlink, pane);
        tree.expand(format)
    }
}

impl MonitorLink {
    /// Resolves a link only if it still belongs to this session and has a window; otherwise yields `None`.
    /// Mirrors the session-membership guards in `monitor_check_pane()`/`monitor_check_window()`.
    fn for_session(mux: MuxBorrow<'_>, key: WinLinkKey, session: SessionKey) -> Option<Self> {
        mux.with_registry(|registry| {
            let link = registry.winlink(key)?;
            let link_session = link.session_key()?;
            if link_session != session {
                return None;
            }
            let window = link.window_key()?;
            Some(Self {
                key,
                window,
                index: link.index() as u32,
            })
        })
    }
}

/// Applies the live-FD guard in `monitor_check_pane()` and resolves its public ID/current window.
/// Missing pane, endpoint, descriptor or window membership yields `None`; no ownership is retained.
fn live_pane(mux: MuxBorrow<'_>, key: PaneKey) -> Option<(u32, WindowKey)> {
    mux.with_registry_and_pane_process(|registry, processes| {
        let pane = registry.pane(key)?;
        let endpoint = processes
            .get(key)?
            .io()
            .endpoint()?;
        endpoint.descriptor()?;
        let window = pane.window_key()?;
        Some((
            pane.id()
                .get(),
            window,
        ))
    })
}

#[cfg(test)]
mod tests {
    /// Removal detaches the set before releasing its retained session, leaving both stores available.
    #[test]
    fn removing_a_monitor_unpins_its_retained_session_outside_the_registry_borrow() {
        use soma_mux::session::sessions::Sessions;
        use soma_runtime::runtime_startup::build_current_thread;

        use super::{
            DeadlineKind, DeadlineOwner, MonitorNotifyFlags, MonitorRef, MonitorSet, MonitorTargetKind,
        };
        use crate::test_fixtures::{EventsFixture, hook_key, register_session};

        // Given
        let runtime = build_current_thread().unwrap();
        let _entered = runtime.enter();
        let fixture = EventsFixture::new();
        let session = register_session(
            fixture
                .borrow()
                .mux(),
            1,
            b"monitor-capture",
            1,
        );
        let mux = fixture
            .borrow()
            .mux();
        let key = MonitorSet::for_session(
            Sessions::new(mux),
            fixture
                .borrow()
                .monitors()
                .monitors(),
            mux.deadlines(),
            Some(session),
            hook_key(),
        );
        let monitor = MonitorRef::new(
            fixture
                .borrow()
                .monitors(),
            key,
        );
        monitor.subscribe(
            b"capture",
            MonitorTargetKind::MONITOR_SESSION,
            -1,
            b"value",
            MonitorNotifyFlags::INITIAL,
        );
        let sessions = Sessions::new(mux);
        // Leave only the monitor's pin, so premature release becomes observable through reclamation.
        sessions.unpin(session, b"fixture");
        assert!(
            sessions
                .take_reclaimable_session(session)
                .is_none()
        );
        assert!(
            mux.deadlines()
                .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
        );

        // When
        monitor.remove();

        // Then
        fixture.with_monitors_mut(|monitors| {
            assert!(
                monitors
                    .get_mut(key)
                    .is_none()
            );
            assert!(
                sessions
                    .take_reclaimable_session(session)
                    .is_some(),
                "monitor session pin outlived its owner"
            );
        });
        assert!(
            monitor
                .with(|_| ())
                .is_none()
        );
        assert!(
            !mux.deadlines()
                .is_armed(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions)
        );
        monitor.remove();
        assert!(mux.with_registry(|models| {
            models
                .session(session)
                .is_none()
        }));
    }

    mod monitor_registry {
        use std::cell::RefCell;

        use bstr::BString;
        use soma_kernel::model_key::MonitorKey;
        use soma_mux::session::sessions::Sessions;
        use tokio::runtime::{Builder, Runtime};

        use super::super::{
            DeadlineKind, DeadlineOwner, MonitorChange, MonitorNotifyFlags, MonitorObservation, MonitorRef,
            MonitorSet, MonitorTargetKind,
        };
        use crate::monitor::test_fixtures::{key, walked_names};
        use crate::test_fixtures::{EventsFixture, hook_key, install_non_command_defaults};

        #[derive(Debug, PartialEq, Eq)]
        struct Report {
            name: Vec<u8>,
            value: Vec<u8>,
            last: Option<Vec<u8>>,
        }

        fn record_report(change: &MonitorChange, reports: &mut Vec<Report>) {
            reports.push(Report {
                name: change
                    .name()
                    .to_vec(),
                value: change
                    .value()
                    .to_vec(),
                last: change
                    .last()
                    .map(|last| last.to_vec()),
            });
        }

        /// One registered monitor set and the role that owns it.
        ///
        /// The runtime is declared last so it outlives the deadlines the set arms, and
        /// every operation that can arm one runs inside it.
        struct MonitorFixture {
            events: EventsFixture,
            reports: RefCell<Vec<Report>>,
            key: MonitorKey,
            destroyed: bool,
            runtime: Runtime,
        }

        impl MonitorFixture {
            fn new() -> Self {
                let runtime = Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .expect("monitor fixture runtime");
                let events = EventsFixture::new();
                let reports = RefCell::new(Vec::new());
                let key = MonitorSet::for_session(
                    Sessions::new(
                        events
                            .borrow()
                            .mux(),
                    ),
                    events
                        .borrow()
                        .monitors()
                        .monitors(),
                    events
                        .borrow()
                        .mux()
                        .deadlines(),
                    None,
                    hook_key(),
                );
                Self {
                    events,
                    reports,
                    key,
                    destroyed: false,
                    runtime,
                }
            }

            /// The set the fixture's key names, with the state kept private in the monitor module.
            fn with<R>(&self, read: impl FnOnce(&mut MonitorSet) -> R) -> R {
                MonitorRef::new(
                    self.events
                        .borrow()
                        .monitors(),
                    self.key,
                )
                .with(read)
                .expect("the fixture's monitor is still registered")
            }

            fn add<'name>(&mut self, name: &'name str, flags: MonitorNotifyFlags) -> &'name str {
                let _entered = self
                    .runtime
                    .enter();
                MonitorRef::new(
                    self.events
                        .borrow()
                        .monitors(),
                    self.key,
                )
                .subscribe(
                    name.as_bytes(),
                    MonitorTargetKind::MONITOR_SESSION,
                    -1,
                    b"#{session_name}",
                    flags,
                );
                self.with(|monitor| {
                    assert!(
                        monitor
                            .items_mut()
                            .find(name.as_bytes())
                            .is_some()
                    )
                });
                name
            }

            /// Releases the set early, the way a client's teardown does, so a case can
            /// go on to use the key it left behind.
            fn destroy(&mut self) {
                MonitorRef::new(
                    self.events
                        .borrow()
                        .monitors(),
                    self.key,
                )
                .remove();
                self.destroyed = true;
            }

            fn check(&mut self, name: &str, value: &[u8]) {
                let change = MonitorRef::new(
                    self.events
                        .borrow()
                        .monitors(),
                    self.key,
                )
                .check_value(
                    name.as_bytes(),
                    MonitorObservation::Session,
                    (None, None, None),
                    BString::from(value),
                    self.events
                        .borrow()
                        .turn_clock()
                        .now(),
                );
                if let Some(change) = change {
                    record_report(
                        &change,
                        &mut self
                            .reports
                            .borrow_mut(),
                    );
                }
            }
        }

        impl Drop for MonitorFixture {
            fn drop(&mut self) {
                if !self.destroyed {
                    MonitorRef::new(
                        self.events
                            .borrow()
                            .monitors(),
                        self.key,
                    )
                    .remove();
                }
            }
        }

        /// Given a live subscription walk, when its callback replaces the later names,
        /// then the next lookup sees the new name without retaining a registry borrow.
        #[test]
        fn subscription_walk_rechecks_names_after_each_callback() {
            // Given
            let mut fixture = MonitorFixture::new();
            fixture.add("a", MonitorNotifyFlags::empty());
            fixture.add("z", MonitorNotifyFlags::empty());
            let _entered = fixture
                .runtime
                .enter();
            let mut seen = Vec::new();

            // When
            for item in MonitorRef::new(
                fixture
                    .events
                    .borrow()
                    .monitors(),
                fixture.key,
            )
            .subscriptions(|_| true)
            {
                seen.push(
                    item.name
                        .clone(),
                );
                if item.name == b"a" {
                    MonitorRef::new(
                        fixture
                            .events
                            .borrow()
                            .monitors(),
                        fixture.key,
                    )
                    .remove_subscription(b"z");
                    MonitorRef::new(
                        fixture
                            .events
                            .borrow()
                            .monitors(),
                        fixture.key,
                    )
                    .subscribe(
                        b"m\xff",
                        MonitorTargetKind::MONITOR_SESSION,
                        -1,
                        b"value",
                        MonitorNotifyFlags::empty(),
                    );
                }
            }

            // Then
            assert_eq!(seen, [BString::from(b"a"), BString::from(b"m\xff")]);
            assert_eq!(
                MonitorRef::new(
                    fixture
                        .events
                        .borrow()
                        .monitors(),
                    fixture.key
                )
                .fire_count(b"m\xff"),
                0
            );
        }

        /// C monitor.c:201,399 reports inline; the next subscription observes report-time replacement.
        #[test]
        fn report_rechecks_later_subscription_without_overwriting_replacement_history() {
            let mut fixture = MonitorFixture::new();
            install_non_command_defaults(
                fixture
                    .events
                    .borrow()
                    .mux()
                    .globals(),
            );
            fixture
                .events
                .session(b"before");
            fixture.add("a", MonitorNotifyFlags::INITIAL);
            fixture.add("z", MonitorNotifyFlags::INITIAL);
            fixture.check("a", b"prior");
            fixture
                .reports
                .borrow_mut()
                .clear();
            let key = fixture.key;
            let _entered = fixture
                .runtime
                .enter();
            let monitor = MonitorRef::new(
                fixture
                    .events
                    .borrow()
                    .monitors(),
                key,
            );
            let now = fixture
                .events
                .borrow()
                .turn_clock()
                .now();
            let mut scan = monitor.reports(now);
            let change = scan
                .next()
                .expect("first subscription reports");
            record_report(
                &change,
                &mut fixture
                    .reports
                    .borrow_mut(),
            );
            assert_eq!(change.name(), b"a");
            assert!(
                monitor
                    .check_value(
                        b"a",
                        MonitorObservation::Session,
                        (None, None, None),
                        change
                            .value()
                            .to_owned(),
                        now,
                    )
                    .is_none(),
                "the report's value must already be stored"
            );
            monitor.subscribe(
                b"z",
                MonitorTargetKind::MONITOR_SESSION,
                -1,
                b"replacement-\xff",
                MonitorNotifyFlags::INITIAL,
            );
            let change = scan
                .next()
                .expect("replacement subscription reports");
            record_report(
                &change,
                &mut fixture
                    .reports
                    .borrow_mut(),
            );
            assert!(
                scan.next()
                    .is_none()
            );

            assert_eq!(
                *fixture
                    .reports
                    .borrow(),
                [
                    Report {
                        name: b"a".to_vec(),
                        value: b"before".to_vec(),
                        last: Some(b"prior".to_vec())
                    },
                    Report {
                        name: b"z".to_vec(),
                        value: b"replacement-\xff".to_vec(),
                        last: None
                    },
                ]
            );
            assert_eq!(
                MonitorRef::new(
                    fixture
                        .events
                        .borrow()
                        .monitors(),
                    key
                )
                .fire_count(b"z"),
                1
            );
            let next = monitor
                .check_value(b"z", MonitorObservation::Session, (None, None, None), BString::from(b"next"), now)
                .expect("changed replacement value reports");
            assert_eq!(next.last(), Some(bstr::BStr::new(b"replacement-\xff")));
        }

        /// A report may rebind a link; later subscriptions resolve it again before recording history.
        #[test]
        fn all_window_reports_recheck_a_rebound_link_before_the_next_subscription() {
            use soma_kernel::geometry::Size;

            let fixture = MonitorFixture::new();
            let events = fixture
                .events
                .borrow();
            let mux = events.mux();
            install_non_command_defaults(mux.globals());
            let _entered = fixture
                .runtime
                .enter();
            let session = fixture
                .events
                .session(b"session");
            let link = fixture
                .events
                .link_window(session, 0, b"original");
            let replacement = fixture
                .events
                .window(Size {
                    width: 80,
                    height: 24,
                });
            mux.with_registry_mut(|models| {
                models
                    .window_mut(replacement)
                    .unwrap()
                    .rename(BString::from(b"replacement"))
            });
            let monitor = MonitorRef::new(events.monitors(), fixture.key);
            for name in [b"a", b"z"] {
                monitor.subscribe(
                    name,
                    MonitorTargetKind::MONITOR_ALL_WINDOWS,
                    -1,
                    b"#{window_name}",
                    MonitorNotifyFlags::INITIAL,
                );
            }
            let mut scan = monitor.reports(
                events
                    .turn_clock()
                    .now(),
            );
            let change = scan
                .next()
                .expect("first subscription reports");
            record_report(
                &change,
                &mut fixture
                    .reports
                    .borrow_mut(),
            );
            assert_eq!(change.name(), b"a");
            fixture
                .events
                .rebind_window(link, replacement);
            let change = scan
                .next()
                .expect("next subscription sees the rebound link");
            record_report(
                &change,
                &mut fixture
                    .reports
                    .borrow_mut(),
            );
            assert!(
                scan.next()
                    .is_none()
            );
            assert_eq!(
                *fixture
                    .reports
                    .borrow(),
                [
                    Report {
                        name: b"a".to_vec(),
                        value: b"original".to_vec(),
                        last: None
                    },
                    Report {
                        name: b"z".to_vec(),
                        value: b"replacement".to_vec(),
                        last: None
                    },
                ]
            );
            let replacement_id = mux.with_registry(|models| {
                models
                    .window(replacement)
                    .unwrap()
                    .id()
                    .get()
            });
            fixture.with(|set| {
                let history = set
                    .items_mut()
                    .find(b"z")
                    .unwrap()
                    .windows_mut();
                assert_eq!(
                    history
                        .entries()
                        .len(),
                    1
                );
                assert!(history.entries()[0].key == key(replacement_id, 0));
            });
        }

        /// C monitor.c:201,399 reports inline; Rust also rechecks session liveness before the next report.
        #[test]
        fn reports_recheck_session_liveness_before_later_subscriptions() {
            let mut fixture = MonitorFixture::new();
            install_non_command_defaults(
                fixture
                    .events
                    .borrow()
                    .mux()
                    .globals(),
            );
            let session = fixture
                .events
                .session(b"session");
            fixture.add("a", MonitorNotifyFlags::INITIAL);
            fixture.add("z", MonitorNotifyFlags::INITIAL);
            let _entered = fixture
                .runtime
                .enter();

            let now = fixture
                .events
                .borrow()
                .turn_clock()
                .now();
            let mut scan = MonitorRef::new(
                fixture
                    .events
                    .borrow()
                    .monitors(),
                fixture.key,
            )
            .reports(now);
            let change = scan
                .next()
                .expect("first subscription reports");
            record_report(
                &change,
                &mut fixture
                    .reports
                    .borrow_mut(),
            );
            fixture
                .events
                .borrow()
                .mux()
                .with_registry_mut(|models| models.detach_session_indices(session));
            assert!(
                scan.next()
                    .is_none()
            );

            assert_eq!(
                *fixture
                    .reports
                    .borrow(),
                [Report {
                    name: b"a".to_vec(),
                    value: b"session".to_vec(),
                    last: None,
                }]
            );
            assert_eq!(
                MonitorRef::new(
                    fixture
                        .events
                        .borrow()
                        .monitors(),
                    fixture.key
                )
                .fire_count(b"z"),
                0
            );
            assert!(subscriptions_armed(&fixture), "a live set rearms before resolving its context");
        }

        #[test]
        fn value_checks_suppress_the_unrequested_initial_and_unchanged_values() {
            let mut fixture = MonitorFixture::new();
            let item = fixture.add("quiet", MonitorNotifyFlags::empty());

            fixture.check(item, b"before");
            fixture.check(item, b"before");
            fixture.check(item, b"after");

            assert_eq!(
                fixture
                    .reports
                    .borrow()
                    .as_slice(),
                [Report {
                    name: b"quiet".to_vec(),
                    value: b"after".to_vec(),
                    last: Some(b"before".to_vec()),
                }],
                "the callback must read both current and previous bytes before either is released",
            );
            assert_eq!(
                MonitorRef::new(
                    fixture
                        .events
                        .borrow()
                        .monitors(),
                    fixture.key
                )
                .fire_count(b"quiet"),
                1,
            );
        }

        #[test]
        fn initial_and_true_flags_filter_reports_but_keep_the_latest_value() {
            let mut fixture = MonitorFixture::new();
            let item = fixture.add("truth", MonitorNotifyFlags::INITIAL | MonitorNotifyFlags::TRUE_ONLY);

            fixture.check(item, b"0");
            fixture.check(item, b"1");
            fixture.check(item, b"1");
            fixture.check(item, b"0");
            fixture.check(item, b"1");

            assert_eq!(
                fixture
                    .reports
                    .borrow()
                    .as_slice(),
                [
                    Report {
                        name: b"truth".to_vec(),
                        value: b"1".to_vec(),
                        last: Some(b"0".to_vec()),
                    },
                    Report {
                        name: b"truth".to_vec(),
                        value: b"1".to_vec(),
                        last: Some(b"0".to_vec()),
                    },
                ],
                "false values are remembered even when truth filtering suppresses their reports",
            );

            let initial = fixture.add("initial", MonitorNotifyFlags::INITIAL);
            fixture.check(initial, b"first");
            assert_eq!(
                fixture
                    .reports
                    .borrow()
                    .last(),
                Some(&Report {
                    name: b"initial".to_vec(),
                    value: b"first".to_vec(),
                    last: None,
                }),
                "initial notification reports the first observed value with no previous bytes",
            );
        }

        /// Given each notification policy, when values change, then initial and truth filtering stay independent.
        #[test]
        fn notification_policies_report_changes_without_losing_false_history() {
            for (flags, expected_count) in [
                (MonitorNotifyFlags::empty(), 2),
                (MonitorNotifyFlags::INITIAL, 3),
                (MonitorNotifyFlags::TRUE_ONLY, 1),
                (MonitorNotifyFlags::INITIAL | MonitorNotifyFlags::TRUE_ONLY, 2),
            ] {
                // Given
                let mut fixture = MonitorFixture::new();
                let name = fixture.add("policy", flags);

                // When
                for value in [b"1", b"0", b"2", b"2"] {
                    fixture.check(name, value);
                }

                // Then
                let reports = fixture
                    .reports
                    .borrow();
                assert_eq!(reports.len(), expected_count, "flags {flags:?}");
                assert_eq!(
                    reports.last(),
                    Some(&Report {
                        name: b"policy".to_vec(),
                        value: b"2".to_vec(),
                        last: Some(b"0".to_vec()),
                    }),
                    "flags {flags:?}"
                );
            }
        }

        #[test]
        fn report_delivery_can_remove_its_own_subscription() {
            let mut fixture = MonitorFixture::new();
            install_non_command_defaults(
                fixture
                    .events
                    .borrow()
                    .mux()
                    .globals(),
            );
            fixture
                .events
                .session(b"changed");
            fixture.add("self", MonitorNotifyFlags::INITIAL);
            let _entered = fixture
                .runtime
                .enter();
            let monitor = MonitorRef::new(
                fixture
                    .events
                    .borrow()
                    .monitors(),
                fixture.key,
            );
            let now = fixture
                .events
                .borrow()
                .turn_clock()
                .now();
            let mut scan = monitor.reports(now);
            let change = scan
                .next()
                .expect("subscription reports before removal");
            monitor.remove_subscription(b"self");
            assert_eq!(change.value(), b"changed");
            assert!(
                scan.next()
                    .is_none()
            );

            assert_eq!(monitor.fire_count(b"self"), 0);
            assert!(
                monitor
                    .with(|monitor| monitor
                        .items()
                        .is_empty())
                    .unwrap()
            );
            monitor.remove();
        }

        #[test]
        fn report_delivery_can_destroy_its_own_monitor_set() {
            let mut fixture = MonitorFixture::new();
            install_non_command_defaults(
                fixture
                    .events
                    .borrow()
                    .mux()
                    .globals(),
            );
            fixture
                .events
                .session(b"changed");
            fixture.add("self", MonitorNotifyFlags::INITIAL);
            let _entered = fixture
                .runtime
                .enter();
            let monitor = MonitorRef::new(
                fixture
                    .events
                    .borrow()
                    .monitors(),
                fixture.key,
            );
            let now = fixture
                .events
                .borrow()
                .turn_clock()
                .now();
            let mut scan = monitor.reports(now);
            let change = scan
                .next()
                .expect("subscription reports before destruction");
            monitor.remove();
            assert_eq!(change.value(), b"changed");
            assert!(
                scan.next()
                    .is_none()
            );

            assert!(
                monitor
                    .with(|_| ())
                    .is_none()
            );
        }

        #[test]
        fn subscription_replacement_and_remove_reset_then_drop_subscription_state() {
            let mut fixture = MonitorFixture::new();
            let original = fixture.add("replace", MonitorNotifyFlags::INITIAL);
            fixture.check(original, b"old");
            fixture.with(|monitor| {
                let target = monitor
                    .items_mut()
                    .find(original.as_bytes())
                    .unwrap()
                    .panes_mut()
                    .observe(key(9, 2));
                target.last = Some(
                    b"target-old"
                        .as_slice()
                        .into(),
                );
            });

            let replacement = fixture.add("replace", MonitorNotifyFlags::empty());

            fixture.with(|monitor| {
                let replacement = monitor
                    .items_mut()
                    .find(replacement.as_bytes())
                    .unwrap();
                assert_eq!(replacement.fire_count(), 0);
                assert!(
                    replacement
                        .check_value(b"replace", MonitorObservation::Session, BString::from(b"new"), 0,)
                        .is_none(),
                    "a replacement has no previous session value"
                );
                assert!(
                    replacement
                        .panes_mut()
                        .entries()
                        .is_empty()
                );
            });
            assert_eq!(
                fixture.with(|monitor| walked_names(monitor.items_mut())),
                [b"replace".to_vec()],
                "replacement keeps one registry entry and none of the dropped item's state",
            );

            MonitorRef::new(
                fixture
                    .events
                    .borrow()
                    .monitors(),
                fixture.key,
            )
            .remove_subscription(b"replace");
            assert!(fixture.with(|monitor| {
                monitor
                    .items()
                    .is_empty()
            }));
            assert_eq!(
                MonitorRef::new(
                    fixture
                        .events
                        .borrow()
                        .monitors(),
                    fixture.key
                )
                .fire_count(b"replace"),
                0,
                "a removed subscription is no longer queryable",
            );
        }

        /// The deadline a set arms while it has subscriptions.
        fn subscriptions_armed(fixture: &MonitorFixture) -> bool {
            let mux = fixture
                .events
                .borrow()
                .mux();
            mux.deadlines()
                .is_armed(DeadlineOwner::Monitor(fixture.key), DeadlineKind::MonitorSubscriptions)
        }

        /// Given a registered set, when subscriptions are replaced and re-added, then one timer retains its rank.
        #[test]
        fn replacement_keeps_the_timer_and_readding_reuses_its_order() {
            // Given
            let mut fixture = MonitorFixture::new();
            let order = fixture.with(|monitor| monitor.deadline_order());
            fixture.add("timer", MonitorNotifyFlags::empty());
            let revision = fixture
                .events
                .borrow()
                .mux()
                .deadlines()
                .records()
                .borrow()
                .revision_cutoff();

            // When / Then
            fixture.add("timer", MonitorNotifyFlags::INITIAL);
            assert_eq!(
                fixture
                    .events
                    .borrow()
                    .mux()
                    .deadlines()
                    .records()
                    .borrow()
                    .revision_cutoff(),
                revision,
                "replacement reset the timer"
            );
            assert!(subscriptions_armed(&fixture), "replacement disarmed the timer");

            MonitorRef::new(
                fixture
                    .events
                    .borrow()
                    .monitors(),
                fixture.key,
            )
            .remove_subscription(b"timer");
            assert!(!subscriptions_armed(&fixture), "removing the last subscription kept the timer");
            fixture.add("timer", MonitorNotifyFlags::empty());
            assert!(subscriptions_armed(&fixture), "readding did not arm the timer");
            assert_eq!(fixture.with(|monitor| monitor.deadline_order()), order, "readding changed the rank");

            fixture.destroy();
            assert!(!subscriptions_armed(&fixture), "destroying the set kept the timer");
        }

        #[test]
        fn a_subscribed_set_arms_its_timer_and_an_emptied_one_gives_it_back() {
            let mut fixture = MonitorFixture::new();
            assert!(!subscriptions_armed(&fixture), "an empty set arms nothing");

            fixture.add("armed", MonitorNotifyFlags::empty());
            assert!(subscriptions_armed(&fixture));

            MonitorRef::new(
                fixture
                    .events
                    .borrow()
                    .monitors(),
                fixture.key,
            )
            .remove_subscription(b"armed");
            assert!(!subscriptions_armed(&fixture), "the last subscription leaving is what disarms the timer",);
        }

        /// Given two subscriptions, when one NUL-terminated name is removed, then the other keeps its timer and statistics.
        #[test]
        fn removing_one_name_keeps_other_subscription_statistics_and_deadline() {
            // Given
            let mut fixture = MonitorFixture::new();
            fixture.add("first", MonitorNotifyFlags::INITIAL);
            let second = fixture.add("second", MonitorNotifyFlags::INITIAL);
            fixture.check(second, b"raw-\xff");
            let monitor = MonitorRef::new(
                fixture
                    .events
                    .borrow()
                    .monitors(),
                fixture.key,
            );
            let time = monitor.fire_time(b"second");
            assert_eq!(monitor.fire_count(b"second"), 1);
            assert_eq!(
                time,
                fixture
                    .events
                    .borrow()
                    .turn_clock()
                    .now(),
                "fire time differs from the server turn"
            );

            // When
            monitor.remove_subscription(b"first\0second");

            // Then
            assert!(subscriptions_armed(&fixture), "remaining subscription lost its timer");
            assert_eq!(monitor.fire_count(b"second"), 1);
            assert_eq!(monitor.fire_time(b"second"), time);
            assert_eq!(fixture.with(|set| walked_names(set.items_mut())), vec![b"second".to_vec()]);
            monitor.remove_subscription(b"second");
            assert_eq!(monitor.fire_count(b"second"), 0);
            assert_eq!(monitor.fire_time(b"second"), 0);
            assert!(!subscriptions_armed(&fixture), "empty monitor retained its deadline");
        }

        #[test]
        fn destroying_a_set_releases_its_registry_entry_and_its_deadline() {
            let mut fixture = MonitorFixture::new();
            fixture.add("doomed", MonitorNotifyFlags::empty());
            assert!(subscriptions_armed(&fixture));

            fixture.destroy();

            assert!(
                MonitorRef::new(
                    fixture
                        .events
                        .borrow()
                        .monitors(),
                    fixture.key
                )
                .with(|_| ())
                .is_none(),
                "the registry entry goes with the set",
            );
            assert!(
                !subscriptions_armed(&fixture),
                "a destroyed set must leave no deadline behind to fire at it",
            );
        }

        #[test]
        fn a_key_outliving_its_set_is_inert_rather_than_fatal() {
            let mut fixture = MonitorFixture::new();
            fixture.add("stale", MonitorNotifyFlags::INITIAL);
            fixture.destroy();

            // Owners tear their monitor down while their own teardown is still
            // running, so the key they hold outlives the set it named.
            {
                MonitorRef::new(
                    fixture
                        .events
                        .borrow()
                        .monitors(),
                    fixture.key,
                )
                .subscribe(
                    b"stale",
                    MonitorTargetKind::MONITOR_SESSION,
                    -1,
                    b"#{session_name}",
                    MonitorNotifyFlags::empty(),
                );
                MonitorRef::new(
                    fixture
                        .events
                        .borrow()
                        .monitors(),
                    fixture.key,
                )
                .remove_subscription(b"stale");
                MonitorRef::new(
                    fixture
                        .events
                        .borrow()
                        .monitors(),
                    fixture.key,
                )
                .remove();

                assert_eq!(
                    MonitorRef::new(
                        fixture
                            .events
                            .borrow()
                            .monitors(),
                        fixture.key
                    )
                    .fire_count(b"stale"),
                    0,
                );
                assert_eq!(
                    MonitorRef::new(
                        fixture
                            .events
                            .borrow()
                            .monitors(),
                        fixture.key
                    )
                    .fire_time(b"stale"),
                    0,
                );
            }
            assert!(
                MonitorRef::new(
                    fixture
                        .events
                        .borrow()
                        .monitors(),
                    fixture.key
                )
                .with(|_| ())
                .is_none(),
                "nothing re-registered the set behind the stale key",
            );
        }
    }
}
