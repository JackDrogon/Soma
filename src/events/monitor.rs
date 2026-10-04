use crate::app::{core::CoreState, driver::IoContext};
pub use crate::format::FormatTree;
use crate::format::{FormatFlags, FormatTag, format_true};
use crate::mux::model::{ClientKey, MonitorKey, PaneKey, SessionKey, WinLinkKey, WindowKey};

use crate::mux::{PaneId, WindowId};
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use bstr::{BStr, BString, ByteSlice};
use std::mem;

use crate::platform::bytes::c_string_bytes;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

use super::events_own;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct MonitorTargetKind(u32);
impl MonitorTargetKind {
    pub const MONITOR_SESSION: Self = Self(0);
    pub const MONITOR_PANE: Self = Self(1);
    pub const MONITOR_ALL_PANES: Self = Self(2);
    pub const MONITOR_WINDOW: Self = Self(3);
    pub const MONITOR_ALL_WINDOWS: Self = Self(4);
}
pub struct MonitorChange {
    name: BString,
    value: BString,
    last: Option<BString>,
    client: Option<ClientKey>,
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    pane: Option<PaneKey>,
}

impl MonitorChange {
    /// The event name for this report.
    pub(crate) fn name(&self) -> &BStr {
        self.name
            .as_bstr()
    }

    /// The current expanded value.
    pub(crate) fn value(&self) -> &BStr {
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
    pub(crate) fn client_key(&self) -> Option<ClientKey> {
        self.client
    }

    /// The reported session identity.
    pub(crate) fn session_key(&self) -> Option<SessionKey> {
        self.session
    }

    /// The reported winlink identity.
    pub(crate) fn winlink_key(&self) -> Option<WinLinkKey> {
        self.winlink
    }

    /// The reported pane identity.
    pub(crate) fn pane_key(&self) -> Option<PaneKey> {
        self.pane
    }
}
type MonitorCallback = dyn for<'a> Fn(&'a CoreState, &MonitorChange);

/// One client's or session's subscriptions, and the timer that checks them.
///
/// Outside this file a set is named by its [`MonitorKey`]; what it owns and
/// where it lives are this file's business. [`ModelRegistry`] holds the `Box`,
/// and [`MonitorRef::remove`] releases the owner outside a registry borrow.
///
/// [`ModelRegistry`]: crate::mux::model::ModelRegistry
pub struct MonitorSet {
    client: Option<ClientKey>,
    session: Option<SessionKey>,
    cb: Rc<MonitorCallback>,
    items: MonitorItems,
    deadline_order: DeadlineDispatchOrder,
    generation: u32,
}

/// A keyed monitor view; callbacks never retain a borrow of its registered set.
#[derive(Clone, Copy)]
pub(crate) struct MonitorRef<'a> {
    core: &'a CoreState,
    key: MonitorKey,
}

impl<'a> MonitorRef<'a> {
    /// Borrows one registered monitor without keeping a registry borrow alive.
    pub(crate) const fn new(core: &'a CoreState, key: MonitorKey) -> Self {
        Self {
            core,
            key,
        }
    }

    /// Removes this set, its deadline and retained targets; an already removed key is inert.
    pub(crate) fn remove(self) {
        let core = self.core;
        core.remove_deadline_owner(DeadlineOwner::Monitor(self.key));
        // Releasing retained targets may re-enter the registry.
        let Some(mut owner) = core.with_registry_mut(|registry| registry.remove_monitor(self.key)) else {
            return;
        };
        drop(
            owner
                .items
                .take_all(),
        );
        if let Some(session) = owner.session {
            core.sessions()
                .unpin(session, b"monitor_destroy");
        }
        drop(owner);
    }

    /// Borrows this registered set for a non-reentrant state change.
    fn with<R>(self, use_monitor: impl FnOnce(&mut MonitorSet) -> R) -> Option<R> {
        self.core
            .with_registry_mut(|registry| {
                registry
                    .monitor_mut(self.key)
                    .map(use_monitor)
            })
    }

    /// Returns a subscription's fire count, or zero after its removal.
    pub(crate) fn fire_count(self, name: &[u8]) -> u32 {
        self.with(|monitor| {
            monitor
                .items
                .find(c_string_bytes(name))
                .map_or(0, |item| item.fire_count)
        })
        .unwrap_or(0)
    }

    /// Returns a subscription's last fire time, or zero after its removal.
    pub(crate) fn fire_time(self, name: &[u8]) -> i64 {
        self.with(|monitor| {
            monitor
                .items
                .find(c_string_bytes(name))
                .map_or(0, |item| item.fire_time)
        })
        .unwrap_or(0)
    }
}

/// One subscription: what to expand, where to expand it, and what it last
/// reported.
struct MonitorItem {
    name: BString,
    format: BString,
    r#type: MonitorTargetKind,
    id: i32,
    flags: MonitorNotifyFlags,
    /// Value a session subscription last reported. The pane and window kinds
    /// keep one of these per target instead, because they expand the format
    /// once for each.
    last: Option<BString>,
    panes: MonitorTargets,
    windows: MonitorTargets,
    fire_count: u32,
    fire_time: i64,
}

#[derive(Clone)]
pub struct MonitorSubscription {
    pub name: BString,
    pub format: BString,
    pub r#type: MonitorTargetKind,
    pub id: i32,
}

/// Which pane or window, in which winlink, a value was observed for.
///
/// Upstream kept two trees keyed on `(pane, idx)` and `(window, idx)`. They
/// differed only in the name of the id, so both orders are this one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct MonitorTargetKey {
    id: u32,
    idx: u32,
}

#[derive(Clone, Copy)]
enum MonitorObservation {
    Session,
    Pane(MonitorTargetKey, Option<u32>),
    Window(MonitorTargetKey, Option<u32>),
}

#[derive(Clone, Copy)]
enum MonitorEntity {
    Pane(PaneKey),
    Window,
}

#[derive(Clone, Copy)]
struct MonitorContext {
    client: Option<ClientKey>,
    session: SessionKey,
}

type MonitorReportTarget = (Option<SessionKey>, Option<WinLinkKey>, Option<PaneKey>);

/// One target a subscription is observing.
struct MonitorTarget {
    key: MonitorTargetKey,
    /// Value last reported for this target, absent until the first scan.
    last: Option<BString>,
    /// Scan that last refreshed this target; see [`MonitorTargets::sweep`].
    generation: u32,
}

bitflags::bitflags! {
    /// Whether to report the first observation and suppress false format values.
    #[derive(Clone, Copy, Debug)]
    pub(crate) struct MonitorNotifyFlags: u8 {
        const INITIAL = 0x1;
        const TRUE_ONLY = 0x2;
    }
}

impl MonitorRef<'_> {
    fn context(self) -> Option<MonitorContext> {
        let core = self.core;
        let (client, retained_session) = self.with(|monitor| (monitor.client, monitor.session))?;
        let session = if let Some(client_key) = client {
            core.with_registry(|registry| {
                registry
                    .client(client_key)?
                    .session_key()
            })?
        } else if let Some(session_key) = retained_session {
            session_key
        } else {
            core.with_registry(|registry| registry.first_session_key())?
        };

        // A retained session can remain allocated after it stops being a public
        // session. C checked its id index here, so the keyed form does the same.
        core.with_registry(|registry| {
            let stored = registry.session(session)?;
            (registry.session_key_by_id(stored.id()) == Some(session)).then_some(MonitorContext {
                client,
                session,
            })
        })
    }
}

impl MonitorContext {
    fn expand(
        self,
        core: &CoreState,
        winlink: Option<WinLinkKey>,
        pane: Option<PaneKey>,
        format: &[u8],
    ) -> BString {
        let (client, session, winlink, pane) = core.with_registry(|registry| {
            (
                self.client
                    .filter(|&key| {
                        registry
                            .client(key)
                            .is_some()
                    }),
                registry
                    .session(self.session)
                    .and_then(|session| session.key()),
                winlink.filter(|&key| {
                    registry
                        .winlink(key)
                        .is_some()
                }),
                pane.filter(|&key| {
                    registry
                        .pane(key)
                        .is_some()
                }),
            )
        });
        let mut tree = FormatTree::new_no_jobs(core, None, None, FormatTag::None, FormatFlags::NO_JOBS);
        tree.defaults_by_key(client, session, winlink, pane);
        tree.expand(format)
    }
}
/// The targets one subscription observes, in `(id, idx)` order.
#[derive(Default)]
struct MonitorTargets {
    entries: Vec<MonitorTarget>,
}

impl MonitorTargets {
    fn observe(&mut self, key: MonitorTargetKey) -> &mut MonitorTarget {
        let slot = match self
            .entries
            .binary_search_by_key(&key, |target| target.key)
        {
            Ok(slot) => slot,
            Err(slot) => {
                self.entries
                    .insert(
                        slot,
                        MonitorTarget {
                            key,
                            last: None,
                            generation: 0,
                        },
                    );
                slot
            }
        };
        &mut self.entries[slot]
    }

    fn sweep(&mut self, generation: u32) {
        self.entries
            .retain(|target| target.generation == generation);
    }
}

/// The subscriptions one monitor set owns, in bytewise name order.
#[derive(Default)]
struct MonitorItems {
    entries: Vec<MonitorItem>,
}

impl MonitorItems {
    fn slot(&self, name: &[u8]) -> Result<usize, usize> {
        self.entries
            .binary_search_by(|item| item.name[..].cmp(name))
    }

    fn find(&mut self, name: &[u8]) -> Option<&mut MonitorItem> {
        let slot = self
            .slot(name)
            .ok()?;
        Some(&mut self.entries[slot])
    }

    fn replace(&mut self, item: MonitorItem) {
        match self.slot(&item.name) {
            Ok(slot) => self.entries[slot] = item,
            Err(slot) => {
                self.entries
                    .insert(slot, item);
            }
        }
    }

    fn forget(&mut self, name: &[u8]) {
        if let Ok(slot) = self.slot(name) {
            self.entries
                .remove(slot);
        }
    }

    fn is_empty(&self) -> bool {
        self.entries
            .is_empty()
    }

    fn has_type(&self, kind: MonitorTargetKind) -> bool {
        self.entries
            .iter()
            .any(|item| item.r#type == kind)
    }

    fn take_all(&mut self) -> Vec<MonitorItem> {
        mem::take(&mut self.entries)
    }
}

impl MonitorRef<'_> {
    // Snapshot only one subscription so callbacks may remove or register the next one.
    fn next_subscription(
        self,
        name: Option<&[u8]>,
        accepts: impl Fn(MonitorTargetKind) -> bool,
    ) -> Option<MonitorSubscription> {
        self.with(|monitor| {
            for item in &monitor
                .items
                .entries
            {
                let follows = match name {
                    Some(name) => &item.name[..] > name,
                    None => true,
                };
                if follows && accepts(item.r#type) {
                    return Some(MonitorSubscription {
                        name: Clone::clone(&item.name),
                        format: Clone::clone(&item.format),
                        r#type: item.r#type,
                        id: item.id,
                    });
                }
            }
            None
        })?
    }

    fn for_each_subscription(
        self,
        accepts: impl Fn(MonitorTargetKind) -> bool + Copy,
        mut use_item: impl FnMut(MonitorSubscription),
    ) {
        let mut previous: Option<BString> = None;
        while let Some(item) = self.next_subscription(
            previous
                .as_ref()
                .map(|name| name.as_slice()),
            accepts,
        ) {
            previous = Some(Clone::clone(&item.name));
            use_item(item);
        }
    }

    fn check_value(
        self,
        name: &[u8],
        observation: MonitorObservation,
        target: MonitorReportTarget,
        value: BString,
    ) {
        let core = self.core;
        let fire_time = core.with_server_state(|state| state.current_time());
        let report = self
            .with(|set| {
                let callback = Rc::clone(&set.cb);
                let client = set.client;
                let item = set
                    .items
                    .find(name)?;
                let flags = item.flags;
                let last = match observation {
                    MonitorObservation::Session => &mut item.last,
                    MonitorObservation::Pane(target, generation) => {
                        let observed = item
                            .panes
                            .observe(target);
                        if let Some(generation) = generation {
                            observed.generation = generation;
                        }
                        &mut observed.last
                    }
                    MonitorObservation::Window(target, generation) => {
                        let observed = item
                            .windows
                            .observe(target);
                        if let Some(generation) = generation {
                            observed.generation = generation;
                        }
                        &mut observed.last
                    }
                };
                if last
                    .as_ref()
                    .map(|last| last.as_slice())
                    == Some(value.as_slice())
                {
                    return None;
                }

                let previous = last.replace(value);
                let current = last
                    .as_ref()
                    .expect("the expansion was just stored");
                if previous.is_none() && !flags.contains(MonitorNotifyFlags::INITIAL) {
                    return None;
                }
                if flags.contains(MonitorNotifyFlags::TRUE_ONLY) && !format_true(current) {
                    return None;
                }

                crate::log_debug!(
                    "monitor_report: {} changed to {}",
                    crate::app::log::LogBytes::new(name),
                    crate::app::log::LogBytes::new(current),
                );
                item.fire_count += 1;
                item.fire_time = fire_time;
                let (session, winlink, pane) = target;
                Some((
                    callback,
                    MonitorChange {
                        name: events_own(name),
                        value: Clone::clone(current),
                        last: previous,
                        client,
                        session,
                        winlink,
                        pane,
                    },
                ))
            })
            .flatten();

        if let Some((callback, change)) = report {
            callback(core, &change);
        }
    }
}

#[derive(Clone, Copy)]
struct MonitorLink {
    key: WinLinkKey,
    window: WindowKey,
    index: u32,
}

impl MonitorLink {
    fn for_session(core: &CoreState, key: WinLinkKey, session: SessionKey) -> Option<Self> {
        core.with_registry(|registry| {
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

impl MonitorRef<'_> {
    fn window_links(self, window: WindowKey) -> Option<Vec<WinLinkKey>> {
        self.core
            .with_registry(|registry| {
                let window = registry.window_storage(window)?;
                Some(
                    window
                        .winlinks()
                        .to_vec(),
                )
            })
    }
}

// Only panes with a live endpoint participate in monitor expansions.
fn live_pane(core: &CoreState, key: PaneKey) -> Option<(u32, WindowKey)> {
    core.with_registry(|registry| {
        let pane = registry.pane(key)?;
        let endpoint = pane.endpoint()?;
        endpoint.descriptor()?;
        let window = pane.window_key()?;
        Some((
            pane.id()
                .get(),
            window,
        ))
    })
}

impl MonitorRef<'_> {
    fn window_id(self, key: WindowKey) -> Option<u32> {
        self.core
            .with_registry(|registry| {
                let window = registry.window_storage(key)?;
                Some(
                    window
                        .id()
                        .get(),
                )
            })
    }
    fn check_session(self, item: &MonitorSubscription) {
        let Some(context) = self.context() else {
            return;
        };
        let value = context.expand(self.core, None, None, &item.format);
        self.check_value(&item.name, MonitorObservation::Session, (Some(context.session), None, None), value);
    }

    fn check_item(
        self,
        item: &MonitorSubscription,
        context: MonitorContext,
        link: MonitorLink,
        entity: MonitorEntity,
        generation: Option<u32>,
    ) {
        let (observation, pane) = match entity {
            MonitorEntity::Pane(pane) => {
                let Some((pane_id, pane_window)) = live_pane(self.core, pane) else {
                    return;
                };
                if pane_window != link.window {
                    return;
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
                let Some(window_id) = self.window_id(link.window) else {
                    return;
                };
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
        let value = context.expand(self.core, Some(link.key), pane, &item.format);
        let target = (Some(context.session), Some(link.key), pane);
        self.check_value(&item.name, observation, target, value);
    }

    fn check_pane(self, item: &MonitorSubscription) {
        let core = self.core;
        if item.id < 0 {
            return;
        }
        let pane_id = PaneId::new(item.id as u32);
        let Some(pane_key) = core.with_registry(|registry| registry.pane_key_by_id(pane_id)) else {
            return;
        };
        let Some((_, window_key)) = live_pane(core, pane_key) else {
            return;
        };
        let Some(links) = self.window_links(window_key) else {
            return;
        };
        for link_key in links {
            let Some(context) = self.context() else {
                return;
            };
            let Some(link) = MonitorLink::for_session(core, link_key, context.session) else {
                continue;
            };
            self.check_item(item, context, link, MonitorEntity::Pane(pane_key), None);
        }
    }

    fn check_window(self, item: &MonitorSubscription) {
        let core = self.core;
        if item.id < 0 {
            return;
        }
        let window_id = WindowId::new(item.id as u32);
        let Some(window_key) = core.with_registry(|registry| registry.window_key_by_id(window_id)) else {
            return;
        };
        if self
            .window_id(window_key)
            .is_none()
        {
            return;
        }
        let Some(links) = self.window_links(window_key) else {
            return;
        };
        for link_key in links {
            let Some(context) = self.context() else {
                return;
            };
            let Some(link) = MonitorLink::for_session(core, link_key, context.session) else {
                continue;
            };
            self.check_item(item, context, link, MonitorEntity::Window, None);
        }
    }

    fn sweep(self, item: MonitorSubscription, generation: u32) {
        self.with(|monitor| {
            let items = &mut monitor.items;
            let Some(current) = items.find(&item.name) else {
                return;
            };
            match item.r#type {
                MonitorTargetKind::MONITOR_ALL_PANES => MonitorTargets::sweep(&mut current.panes, generation),
                MonitorTargetKind::MONITOR_ALL_WINDOWS => {
                    MonitorTargets::sweep(&mut current.windows, generation)
                }
                _ => unreachable!(),
            }
        });
    }

    fn check_all(self, kind: MonitorTargetKind) {
        let core = self.core;
        let Some(context) = self.context() else {
            return;
        };
        let Some(generation) = self.with(MonitorSet::next_generation) else {
            return;
        };
        let Some(links) = core.with_registry(|registry| registry.session_winlink_keys(context.session)) else {
            return;
        };
        for link_key in links {
            let Some(link) = MonitorLink::for_session(core, link_key, context.session) else {
                continue;
            };
            match kind {
                MonitorTargetKind::MONITOR_ALL_PANES => {
                    let Some(panes) = core.with_registry(|registry| registry.window_pane_keys(link.window))
                    else {
                        continue;
                    };
                    for pane_key in panes {
                        self.for_each_subscription(
                            |candidate| candidate == kind,
                            |item| {
                                let Some(context) = self.context() else {
                                    return;
                                };
                                let Some(link) = MonitorLink::for_session(core, link_key, context.session)
                                else {
                                    return;
                                };
                                self.check_item(
                                    &item,
                                    context,
                                    link,
                                    MonitorEntity::Pane(pane_key),
                                    Some(generation),
                                );
                            },
                        );
                    }
                }
                MonitorTargetKind::MONITOR_ALL_WINDOWS => {
                    self.for_each_subscription(
                        |candidate| candidate == kind,
                        |item| {
                            let Some(context) = self.context() else {
                                return;
                            };
                            let Some(link) = MonitorLink::for_session(core, link_key, context.session) else {
                                return;
                            };
                            self.check_item(&item, context, link, MonitorEntity::Window, Some(generation));
                        },
                    );
                }
                _ => unreachable!(),
            }
        }
        self.for_each_subscription(
            |candidate| candidate == kind,
            |item| {
                self.sweep(item, generation);
            },
        );
    }

    fn arm(self) {
        let core = self.core;
        let owner = DeadlineOwner::Monitor(self.key);
        if core.is_armed(owner, DeadlineKind::MonitorSubscriptions) {
            return;
        }
        let Some(order) = self.with(|monitor| monitor.deadline_order) else {
            return;
        };
        core.arm(owner, DeadlineKind::MonitorSubscriptions, order, Instant::now() + Duration::from_secs(1));
    }

    fn check(self) {
        crate::log_debug!("monitor_timer: timer fired");
        self.arm();
        if self
            .context()
            .is_none()
        {
            return;
        }
        let kinds = self.with(|monitor| {
            let items = &monitor.items;
            (
                items.has_type(MonitorTargetKind::MONITOR_SESSION),
                items.has_type(MonitorTargetKind::MONITOR_ALL_PANES),
                items.has_type(MonitorTargetKind::MONITOR_ALL_WINDOWS),
            )
        });
        let Some((have_session, have_all_panes, have_all_windows)) = kinds else {
            return;
        };
        if have_session {
            self.for_each_subscription(
                |kind| kind == MonitorTargetKind::MONITOR_SESSION,
                |item| self.check_session(&item),
            );
        }
        self.for_each_subscription(
            |kind| kind == MonitorTargetKind::MONITOR_PANE || kind == MonitorTargetKind::MONITOR_WINDOW,
            |item| match item.r#type {
                MonitorTargetKind::MONITOR_PANE => self.check_pane(&item),
                MonitorTargetKind::MONITOR_WINDOW => self.check_window(&item),
                _ => unreachable!(),
            },
        );
        if have_all_panes {
            self.check_all(MonitorTargetKind::MONITOR_ALL_PANES);
        }
        if have_all_windows {
            self.check_all(MonitorTargetKind::MONITOR_ALL_WINDOWS);
        }
    }
}

impl MonitorSet {
    /// A set may scan more than u32 times; zero remains the unseen marker.
    fn next_generation(&mut self) -> u32 {
        self.generation = self
            .generation
            .wrapping_add(1);
        if self.generation == 0 {
            self.generation = 1;
        }
        self.generation
    }

    fn register(
        core: &CoreState,
        client: Option<ClientKey>,
        session: Option<SessionKey>,
        cb: impl for<'a> Fn(&'a CoreState, &MonitorChange) + 'static,
    ) -> MonitorKey {
        let deadline_order = core.new_deadline_order();
        let cb: Rc<MonitorCallback> = Rc::new(cb);
        let owner = Box::new(MonitorSet {
            client,
            session,
            cb,
            items: MonitorItems::default(),
            deadline_order,
            generation: 0,
        });
        core.with_registry_mut(|registry| registry.insert_monitor(owner))
    }
    /// Registers subscriptions and retains their optional session target.
    pub(crate) fn for_session(
        core: &CoreState,
        session: Option<SessionKey>,
        cb: impl for<'a> Fn(&'a CoreState, &MonitorChange) + 'static,
    ) -> MonitorKey {
        if let Some(session) = session {
            core.sessions()
                .pin(session, b"monitor_create_session");
        }
        Self::register(core, None, session, cb)
    }
}
/// Registers subscriptions whose expansion target follows this client.
pub(crate) fn monitor_create_client(
    core: &CoreState,
    client: ClientKey,
    cb: impl for<'a> Fn(&'a CoreState, &MonitorChange) + 'static,
) -> MonitorKey {
    MonitorSet::register(core, Some(client), None, cb)
}
/// Checks subscriptions only for a monitor deadline owned by this role.
pub(crate) fn monitor_handle_deadline(io: &mut IoContext<'_>, due: DueDeadline) {
    let DeadlineOwner::Monitor(key) = due.owner else {
        return;
    };
    if due.kind != DeadlineKind::MonitorSubscriptions {
        return;
    }
    MonitorRef::new(io.core(), key).check();
}

fn monitor_target_id(value: &[u8], prefix: u8) -> Option<i32> {
    let mut digits = value.strip_prefix(&[prefix])?;
    while digits
        .first()
        .is_some_and(u8::is_ascii_whitespace)
    {
        digits = &digits[1..];
    }
    let negative = match digits.first() {
        Some(b'+') => {
            digits = &digits[1..];
            false
        }
        Some(b'-') => {
            digits = &digits[1..];
            true
        }
        _ => false,
    };
    let length = digits
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    if length == 0 {
        return None;
    }
    let number = std::str::from_utf8(&digits[..length])
        .ok()?
        .parse::<i32>()
        .ok()?;
    let number = if negative { -number } else { number };
    (number >= 0).then_some(number)
}

/// Parses `name:target:format`, preserving every byte after the second colon.
pub fn monitor_parse(value: &[u8]) -> Option<MonitorSubscription> {
    let value = c_string_bytes(value);
    let mut parts = value.splitn(3, |byte| *byte == b':');
    let name = parts.next()?;
    let target = parts.next()?;
    let format = parts.next()?;
    let (r#type, id) = match target {
        b"" => (MonitorTargetKind::MONITOR_SESSION, -1),
        b"%*" => (MonitorTargetKind::MONITOR_ALL_PANES, -1),
        b"@*" => (MonitorTargetKind::MONITOR_ALL_WINDOWS, -1),
        _ if target.first() == Some(&b'%') => {
            (MonitorTargetKind::MONITOR_PANE, monitor_target_id(target, b'%')?)
        }
        _ if target.first() == Some(&b'@') => {
            (MonitorTargetKind::MONITOR_WINDOW, monitor_target_id(target, b'@')?)
        }
        _ => return None,
    };
    Some(MonitorSubscription {
        name: events_own(name),
        r#type,
        id,
        format: events_own(format),
    })
}

impl MonitorRef<'_> {
    /// Replaces a named subscription and arms the set's next scan.
    pub(crate) fn subscribe(
        self,
        name: &[u8],
        kind: MonitorTargetKind,
        id: i32,
        format: &[u8],
        flags: MonitorNotifyFlags,
    ) {
        let item = MonitorItem {
            name: events_own(name),
            format: events_own(format),
            r#type: kind,
            id,
            flags,
            last: None,
            panes: MonitorTargets::default(),
            windows: MonitorTargets::default(),
            fire_count: 0,
            fire_time: 0,
        };
        if self
            .with(|monitor| {
                monitor
                    .items
                    .replace(item)
            })
            .is_some()
        {
            self.arm();
        }
    }

    /// Removes one named subscription, disarming the set only after its last subscription leaves.
    pub(crate) fn remove_subscription(self, name: &[u8]) {
        let empty = self.with(|monitor| {
            monitor
                .items
                .forget(c_string_bytes(name));
            monitor
                .items
                .is_empty()
        });
        if empty == Some(true) {
            self.core
                .disarm(DeadlineOwner::Monitor(self.key), DeadlineKind::MonitorSubscriptions);
        }
    }
}
#[cfg(test)]
mod tests {
    mod target_spelling {
        use super::super::*;

        /// Given target IDs with C numeric prefixes, when parsed, then kind and trailing format bytes stay exact.
        #[test]
        fn numeric_target_prefixes_and_invalid_targets_keep_their_contract() {
            for (input, kind, id) in [
                (b"event:%+12tail:raw-\xff:next".as_slice(), MonitorTargetKind::MONITOR_PANE, 12),
                (b"event:@ 7tail:raw-\xff:next", MonitorTargetKind::MONITOR_WINDOW, 7),
            ] {
                let parsed = monitor_parse(input).unwrap();
                assert!(parsed.r#type == kind);
                assert_eq!(parsed.id, id);
                assert_eq!(parsed.format, b"raw-\xff:next");
            }
            for input in [b"event:%-1:x".as_slice(), b"event:%:x"] {
                assert!(monitor_parse(input).is_none());
            }
            let parsed = monitor_parse(b"event:@*:x\0ignored:tail").unwrap();
            assert!(parsed.r#type == MonitorTargetKind::MONITOR_ALL_WINDOWS);
            assert_eq!(parsed.format, b"x");
        }
    }

    mod monitor_registry {
        //! What the monitor registries own, and the order they hand it back in.
        //!
        //! Upstream got these rules from three btrees: one keyed on `strcmp` of a
        //! subscription name, two keyed on a numeric `(id, idx)` pair. Nothing else in
        //! `monitor.rs` re-establishes them, so the walks, the sweep and the teardown
        //! all read them out of the registries directly.
        //!
        //! The registries are plain native values, so a case needs no server, no
        //! options tree and no global fixture to share.

        use std::cell::RefCell;
        use std::ffi::CStr;
        use std::ptr;
        use std::rc::Rc;

        use crate::app::core::{CoreOwner, CoreState};

        use super::super::*;

        /// A subscription with just enough filled in to be ordered, found and replaced.
        fn item(name: &CStr) -> MonitorItem {
            MonitorItem {
                name: events_own(name.to_bytes()),
                format: b"#{pane_dead}"
                    .as_slice()
                    .into(),
                r#type: MonitorTargetKind::MONITOR_SESSION,
                id: 0,
                flags: MonitorNotifyFlags::empty(),
                last: None,
                panes: MonitorTargets::default(),
                windows: MonitorTargets::default(),
                fire_count: 0,
                fire_time: 0,
            }
        }

        /// The names the positional walk visits, which is what every check in
        /// `monitor.rs` sees.
        fn walked_names(items: &mut MonitorItems) -> Vec<Vec<u8>> {
            items
                .entries
                .iter()
                .map(|item| {
                    item.name
                        .to_vec()
                })
                .collect()
        }

        fn key(id: u32, idx: u32) -> MonitorTargetKey {
            MonitorTargetKey {
                id,
                idx,
            }
        }

        /// Given reverse-ordered targets, when storage grows and targets recur, then identity and history survive.
        #[test]
        fn growing_target_storage_preserves_order_and_history() {
            // Given
            let mut targets = MonitorTargets::default();
            for id in (0..128).rev() {
                targets
                    .observe(key(id, 1))
                    .last = Some(BString::from(b"raw-\xff"));
            }

            // When
            targets
                .observe(key(64, 1))
                .generation = 7;

            // Then
            assert_eq!(
                targets
                    .entries
                    .len(),
                128
            );
            for (id, target) in targets
                .entries
                .iter()
                .enumerate()
            {
                assert!(target.key == key(id as u32, 1), "target {id} changed order");
                assert_eq!(
                    target
                        .last
                        .as_ref()
                        .unwrap(),
                    b"raw-\xff"
                );
            }
            assert_eq!(
                targets
                    .observe(key(64, 1))
                    .generation,
                7
            );
        }

        #[test]
        fn subscription_parser_keeps_target_and_format_bytes() {
            for (value, r#type, id, format) in [
                (
                    b"session::#{session_name}".as_slice(),
                    MonitorTargetKind::MONITOR_SESSION,
                    -1,
                    b"#{session_name}".as_slice(),
                ),
                (b"pane:%12:#{pane_id}:tail", MonitorTargetKind::MONITOR_PANE, 12, b"#{pane_id}:tail"),
                (b"panes:%*:x", MonitorTargetKind::MONITOR_ALL_PANES, -1, b"x"),
                (b"window:@7:y", MonitorTargetKind::MONITOR_WINDOW, 7, b"y"),
                (b"windows:@*:z", MonitorTargetKind::MONITOR_ALL_WINDOWS, -1, b"z"),
            ] {
                let parsed = monitor_parse(value).expect("valid subscription");
                assert_eq!(
                    parsed.name,
                    &value[..value
                        .iter()
                        .position(|byte| *byte == b':')
                        .unwrap()]
                );
                assert!(parsed.r#type == r#type);
                assert_eq!(parsed.id, id);
                assert_eq!(parsed.format, format);
            }
            for invalid in [b"missing".as_slice(), b"name:bad:value", b"name:%-1:value"] {
                assert!(monitor_parse(invalid).is_none());
            }
        }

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
            core: CoreOwner,
            reports: Rc<RefCell<Vec<Report>>>,
            key: MonitorKey,
            destroyed: bool,
            runtime: tokio::runtime::Runtime,
        }

        impl MonitorFixture {
            fn new() -> Self {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .expect("monitor fixture runtime");
                let core = crate::app::core::test_support::test_core();
                let expected_core = core.handle();
                let reports = Rc::new(RefCell::new(Vec::new()));
                let key = MonitorSet::for_session(&core, None, {
                    let reports = Rc::clone(&reports);
                    move |core, change| {
                        assert_eq!(core.handle(), expected_core);
                        record_report(change, &mut reports.borrow_mut());
                    }
                });
                Self {
                    core,
                    reports,
                    key,
                    destroyed: false,
                    runtime,
                }
            }

            /// The set the fixture's key names, which the cases reach into to read the
            /// state `monitor.rs` keeps privately.
            fn with<R>(&self, read: impl FnOnce(&mut MonitorSet) -> R) -> R {
                MonitorRef::new(&self.core, self.key)
                    .with(read)
                    .expect("the fixture's monitor is still registered")
            }

            fn add<'name>(&mut self, name: &'name CStr, flags: MonitorNotifyFlags) -> &'name CStr {
                let _entered = self
                    .runtime
                    .enter();
                MonitorRef::new(&self.core, self.key).subscribe(
                    name.to_bytes(),
                    MonitorTargetKind::MONITOR_SESSION,
                    -1,
                    b"#{session_name}",
                    flags,
                );
                self.with(|monitor| {
                    assert!(
                        monitor
                            .items
                            .find(name.to_bytes())
                            .is_some()
                    )
                });
                name
            }

            /// Releases the set early, the way a client's teardown does, so a case can
            /// go on to use the key it left behind.
            fn destroy(&mut self) {
                MonitorRef::new(&self.core, self.key).remove();
                self.destroyed = true;
            }

            fn check(&mut self, name: &CStr, value: &[u8]) {
                MonitorRef::new(&self.core, self.key).check_value(
                    name.to_bytes(),
                    MonitorObservation::Session,
                    (None, None, None),
                    BString::from(value),
                );
            }
        }

        impl Drop for MonitorFixture {
            fn drop(&mut self) {
                if !self.destroyed {
                    MonitorRef::new(&self.core, self.key).remove();
                }
            }
        }

        /// Given a live subscription walk, when its callback replaces the later names,
        /// then the next lookup sees the new name without retaining a registry borrow.
        #[test]
        fn subscription_walk_rechecks_names_after_each_callback() {
            // Given
            let mut fixture = MonitorFixture::new();
            fixture.add(c"a", MonitorNotifyFlags::empty());
            fixture.add(c"z", MonitorNotifyFlags::empty());
            let _entered = fixture
                .runtime
                .enter();
            let mut seen = Vec::new();

            // When
            MonitorRef::new(&fixture.core, fixture.key).for_each_subscription(
                |_| true,
                |item| {
                    seen.push(
                        item.name
                            .clone(),
                    );
                    if item.name == b"a" {
                        MonitorRef::new(&fixture.core, fixture.key).remove_subscription(b"z");
                        MonitorRef::new(&fixture.core, fixture.key).subscribe(
                            b"m\xff",
                            MonitorTargetKind::MONITOR_SESSION,
                            -1,
                            b"value",
                            MonitorNotifyFlags::empty(),
                        );
                    }
                },
            );

            // Then
            assert_eq!(seen, [BString::from(b"a"), BString::from(b"m\xff")]);
            assert_eq!(MonitorRef::new(&fixture.core, fixture.key).fire_count(b"m\xff"), 0);
        }

        #[test]
        fn subscriptions_are_walked_in_bytewise_name_order() {
            let mut items = MonitorItems::default();
            for name in [c"@b", c"@A", c"@a", c"@ab"] {
                items.replace(item(name));
            }

            assert_eq!(
                walked_names(&mut items),
                [b"@A".to_vec(), b"@a".to_vec(), b"@ab".to_vec(), b"@b".to_vec(),],
                "the walk order is `strcmp`'s, not a case-folded or insertion order",
            );
        }

        #[test]
        fn a_repeated_name_replaces_the_subscription_it_had() {
            let mut items = MonitorItems::default();
            items.replace(item(c"@one"));
            let me = items
                .find(b"@one")
                .expect("the subscription was just added");
            me.fire_count = 7;

            items.replace(item(c"@one"));

            assert_eq!(
                walked_names(&mut items),
                [b"@one".to_vec()],
                "a replaced name must not leave a second subscription behind",
            );
            let me = items
                .find(b"@one")
                .expect("the replacement is registered");
            assert_eq!(me.fire_count, 0, "the replacement starts its own firing history",);
        }

        #[test]
        fn forgetting_a_name_leaves_the_others() {
            let mut items = MonitorItems::default();
            for name in [c"@one", c"@two"] {
                items.replace(item(name));
            }

            items.forget(b"@one");
            assert!(
                items
                    .find(b"@one")
                    .is_none()
            );
            assert_eq!(walked_names(&mut items), [b"@two".to_vec()]);

            items.forget(b"@two");
            assert!(items.is_empty(), "an empty registry is what disarms the set's timer",);
        }

        #[test]
        fn teardown_hands_over_every_subscription_at_once() {
            let mut items = MonitorItems::default();
            for name in [c"@one", c"@two"] {
                items.replace(item(name));
            }

            let taken = items.take_all();

            assert_eq!(taken.len(), 2);
            assert!(items.is_empty());
            // The subscriptions are released here, before the set that held them.
            drop(taken);
        }

        #[test]
        fn targets_are_kept_in_numeric_id_then_index_order() {
            let mut targets = MonitorTargets::default();
            for observed in [key(2, 1), key(1, 3), key(1, 2)] {
                let _ = targets.observe(observed);
            }

            assert_eq!(
                targets
                    .entries
                    .iter()
                    .map(|target| (
                        target
                            .key
                            .id,
                        target
                            .key
                            .idx
                    ))
                    .collect::<Vec<_>>(),
                [(1, 2), (1, 3), (2, 1)],
            );
        }

        #[test]
        fn observing_a_known_target_keeps_what_it_remembered() {
            let mut targets = MonitorTargets::default();
            let target = targets.observe(key(1, 0));
            target.last = Some(
                b"on"
                    .as_slice()
                    .into(),
            );
            let first = ptr::from_ref(target);

            let again = targets.observe(key(1, 0));

            assert_eq!(ptr::from_ref(again), first, "a target keeps the address its value lives at");
            assert_eq!(
                again
                    .last
                    .as_ref()
                    .map(|last| last.as_slice()),
                Some(b"on".as_slice())
            );
            assert_eq!(
                targets
                    .entries
                    .len(),
                1
            );
        }

        #[test]
        fn a_sweep_drops_the_targets_the_scan_did_not_reach() {
            let mut targets = MonitorTargets::default();
            for observed in [key(1, 0), key(2, 0), key(3, 0)] {
                let _ = targets.observe(observed);
            }
            targets
                .observe(key(1, 0))
                .generation = 4;
            targets
                .observe(key(3, 0))
                .generation = 4;

            targets.sweep(4);

            assert_eq!(
                targets
                    .entries
                    .iter()
                    .map(|target| target
                        .key
                        .id)
                    .collect::<Vec<_>>(),
                [1, 3],
                "only the targets the current scan refreshed survive it",
            );
        }

        #[test]
        fn value_checks_suppress_the_unrequested_initial_and_unchanged_values() {
            let mut fixture = MonitorFixture::new();
            let item = fixture.add(c"quiet", MonitorNotifyFlags::empty());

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
            assert_eq!(MonitorRef::new(&fixture.core, fixture.key).fire_count(b"quiet"), 1,);
        }

        #[test]
        fn initial_and_true_flags_filter_reports_but_keep_the_latest_value() {
            let mut fixture = MonitorFixture::new();
            let item = fixture.add(c"truth", MonitorNotifyFlags::INITIAL | MonitorNotifyFlags::TRUE_ONLY);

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

            let initial = fixture.add(c"initial", MonitorNotifyFlags::INITIAL);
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
                let name = fixture.add(c"policy", flags);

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
        fn callback_can_remove_its_own_subscription() {
            use std::cell::Cell;
            use std::rc::Rc;

            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("self-removing monitor runtime");
            let _entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let key_slot = Rc::new(Cell::new(None));
            let callback_key = Rc::clone(&key_slot);
            let key = MonitorSet::for_session(&core, None, move |core, _| {
                MonitorRef::new(
                    core,
                    callback_key
                        .get()
                        .expect("monitor key was installed"),
                )
                .remove_subscription(b"self");
            });
            key_slot.set(Some(key));
            MonitorRef::new(&core, key).subscribe(
                b"self",
                MonitorTargetKind::MONITOR_SESSION,
                -1,
                b"value",
                MonitorNotifyFlags::INITIAL,
            );

            MonitorRef::new(&core, key).check_value(
                b"self",
                MonitorObservation::Session,
                (None, None, None),
                BString::from(b"changed"),
            );

            assert_eq!(MonitorRef::new(&core, key).fire_count(b"self"), 0);
            assert!(
                MonitorRef::new(&core, key)
                    .with(|monitor| monitor
                        .items
                        .is_empty())
                    .unwrap()
            );
            MonitorRef::new(&core, key).remove();
        }

        #[test]
        fn callback_can_destroy_its_own_monitor_set() {
            use std::cell::Cell;
            use std::rc::Rc;

            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .expect("self-destroying monitor runtime");
            let _entered = runtime.enter();
            let core = Box::new(CoreState::new());
            let key_slot = Rc::new(Cell::new(None));
            let callback_key = Rc::clone(&key_slot);
            let key = MonitorSet::for_session(&core, None, move |core, _| {
                MonitorRef::new(
                    core,
                    callback_key
                        .get()
                        .expect("monitor key was installed"),
                )
                .remove();
            });
            key_slot.set(Some(key));
            MonitorRef::new(&core, key).subscribe(
                b"self",
                MonitorTargetKind::MONITOR_SESSION,
                -1,
                b"value",
                MonitorNotifyFlags::INITIAL,
            );

            MonitorRef::new(&core, key).check_value(
                b"self",
                MonitorObservation::Session,
                (None, None, None),
                BString::from(b"changed"),
            );

            assert!(
                MonitorRef::new(&core, key)
                    .with(|_| ())
                    .is_none()
            );
        }

        #[test]
        fn subscription_replacement_and_remove_reset_then_drop_subscription_state() {
            let mut fixture = MonitorFixture::new();
            let original = fixture.add(c"replace", MonitorNotifyFlags::INITIAL);
            fixture.check(original, b"old");
            fixture.with(|monitor| {
                let target = monitor
                    .items
                    .find(original.to_bytes())
                    .unwrap()
                    .panes
                    .observe(key(9, 2));
                target.last = Some(
                    b"target-old"
                        .as_slice()
                        .into(),
                );
            });

            let replacement = fixture.add(c"replace", MonitorNotifyFlags::empty());

            fixture.with(|monitor| {
                let replacement = monitor
                    .items
                    .find(replacement.to_bytes())
                    .unwrap();
                assert_eq!(replacement.fire_count, 0);
                assert!(
                    replacement
                        .last
                        .is_none()
                );
                assert!(
                    replacement
                        .panes
                        .entries
                        .is_empty()
                );
            });
            assert_eq!(
                fixture.with(|monitor| walked_names(&mut monitor.items)),
                [b"replace".to_vec()],
                "replacement keeps one registry entry and none of the dropped item's state",
            );

            MonitorRef::new(&fixture.core, fixture.key).remove_subscription(b"replace");
            assert!(fixture.with(|monitor| {
                monitor
                    .items
                    .is_empty()
            }));
            assert_eq!(
                MonitorRef::new(&fixture.core, fixture.key).fire_count(b"replace"),
                0,
                "a removed subscription is no longer queryable",
            );
        }

        #[test]
        fn target_sweep_forgets_values_across_the_nonzero_generation_boundary() {
            let mut fixture = MonitorFixture::new();
            let item = fixture.add(c"targets", MonitorNotifyFlags::INITIAL);
            fixture.with(|monitor| {
                monitor
                    .items
                    .find(item.to_bytes())
                    .unwrap()
                    .r#type = MonitorTargetKind::MONITOR_ALL_PANES;
                monitor.generation = u32::MAX;
            });
            let monitor = MonitorRef::new(&fixture.core, fixture.key);
            let generation = monitor
                .with(MonitorSet::next_generation)
                .expect("the monitor exists");
            assert_eq!(generation, 1, "zero is reserved for an unseen target");

            fixture.with(|monitor| {
                let current = monitor
                    .items
                    .find(item.to_bytes())
                    .unwrap()
                    .panes
                    .observe(key(1, 0));
                current.generation = generation;
            });
            monitor.check_value(
                b"targets",
                MonitorObservation::Pane(key(1, 0), Some(generation)),
                (None, None, None),
                BString::from(b"remembered".as_slice()),
            );
            fixture.with(|monitor| {
                let item = monitor
                    .items
                    .find(item.to_bytes())
                    .unwrap();
                let stale = item
                    .panes
                    .observe(key(2, 0));
                stale.generation = u32::MAX;

                item.panes
                    .sweep(generation);
                assert_eq!(
                    item.panes
                        .entries
                        .len(),
                    1
                );
                assert_eq!(
                    (&item
                        .panes
                        .entries)[0]
                        .last
                        .as_ref()
                        .map(|last| last.as_slice()),
                    Some(b"remembered".as_slice()),
                );
            });
            let next = monitor
                .with(MonitorSet::next_generation)
                .expect("the monitor exists");
            fixture.with(|monitor| {
                let item = monitor
                    .items
                    .find(item.to_bytes())
                    .unwrap();
                item.panes
                    .sweep(next);
                assert!(
                    item.panes
                        .entries
                        .is_empty()
                );
                let observed_again = item
                    .panes
                    .observe(key(1, 0));
                assert!(
                    observed_again
                        .last
                        .is_none(),
                    "a target reappearing after sweep must not inherit the dropped value",
                );
            });
        }

        /// The deadline a set arms while it has subscriptions.
        fn subscriptions_armed(fixture: &MonitorFixture) -> bool {
            fixture
                .core
                .is_armed(DeadlineOwner::Monitor(fixture.key), DeadlineKind::MonitorSubscriptions)
        }

        /// Given a registered set, when subscriptions are replaced and re-added, then one timer retains its rank.
        #[test]
        fn replacement_keeps_the_timer_and_readding_reuses_its_order() {
            // Given
            let mut fixture = MonitorFixture::new();
            let order = fixture.with(|monitor| monitor.deadline_order);
            fixture.add(c"timer", MonitorNotifyFlags::empty());
            let revision = fixture
                .core
                .deadline_revision_cutoff();

            // When / Then
            fixture.add(c"timer", MonitorNotifyFlags::INITIAL);
            assert_eq!(
                fixture
                    .core
                    .deadline_revision_cutoff(),
                revision,
                "replacement reset the timer"
            );
            assert!(subscriptions_armed(&fixture), "replacement disarmed the timer");

            MonitorRef::new(&fixture.core, fixture.key).remove_subscription(b"timer");
            assert!(!subscriptions_armed(&fixture), "removing the last subscription kept the timer");
            fixture.add(c"timer", MonitorNotifyFlags::empty());
            assert!(subscriptions_armed(&fixture), "readding did not arm the timer");
            assert_eq!(fixture.with(|monitor| monitor.deadline_order), order, "readding changed the rank");

            fixture.destroy();
            assert!(!subscriptions_armed(&fixture), "destroying the set kept the timer");
        }

        #[test]
        fn a_subscribed_set_arms_its_timer_and_an_emptied_one_gives_it_back() {
            let mut fixture = MonitorFixture::new();
            assert!(!subscriptions_armed(&fixture), "an empty set arms nothing");

            fixture.add(c"armed", MonitorNotifyFlags::empty());
            assert!(subscriptions_armed(&fixture));

            MonitorRef::new(&fixture.core, fixture.key).remove_subscription(b"armed");
            assert!(!subscriptions_armed(&fixture), "the last subscription leaving is what disarms the timer",);
        }

        /// Given two subscriptions, when one NUL-terminated name is removed, then the other keeps its timer and statistics.
        #[test]
        fn removing_one_name_keeps_other_subscription_statistics_and_deadline() {
            // Given
            let mut fixture = MonitorFixture::new();
            fixture.add(c"first", MonitorNotifyFlags::INITIAL);
            let second = fixture.add(c"second", MonitorNotifyFlags::INITIAL);
            fixture.check(second, b"raw-\xff");
            let monitor = MonitorRef::new(&fixture.core, fixture.key);
            let time = monitor.fire_time(b"second");
            assert_eq!(monitor.fire_count(b"second"), 1);
            assert_eq!(
                time,
                fixture
                    .core
                    .with_server_state(|state| state.current_time()),
                "fire time differs from the server turn"
            );

            // When
            monitor.remove_subscription(b"first\0second");

            // Then
            assert!(subscriptions_armed(&fixture), "remaining subscription lost its timer");
            assert_eq!(monitor.fire_count(b"second"), 1);
            assert_eq!(monitor.fire_time(b"second"), time);
            assert_eq!(fixture.with(|set| walked_names(&mut set.items)), vec![b"second".to_vec()]);
            monitor.remove_subscription(b"second");
            assert_eq!(monitor.fire_count(b"second"), 0);
            assert_eq!(monitor.fire_time(b"second"), 0);
            assert!(!subscriptions_armed(&fixture), "empty monitor retained its deadline");
        }

        #[test]
        fn destroying_a_set_releases_its_registry_entry_and_its_deadline() {
            let mut fixture = MonitorFixture::new();
            fixture.add(c"doomed", MonitorNotifyFlags::empty());
            assert!(subscriptions_armed(&fixture));

            fixture.destroy();

            assert!(
                MonitorRef::new(&fixture.core, fixture.key)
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
            fixture.add(c"stale", MonitorNotifyFlags::INITIAL);
            fixture.destroy();

            // Owners tear their monitor down while their own teardown is still
            // running, so the key they hold outlives the set it named.
            {
                MonitorRef::new(&fixture.core, fixture.key).subscribe(
                    b"stale",
                    MonitorTargetKind::MONITOR_SESSION,
                    -1,
                    b"#{session_name}",
                    MonitorNotifyFlags::empty(),
                );
                MonitorRef::new(&fixture.core, fixture.key).remove_subscription(b"stale");
                MonitorRef::new(&fixture.core, fixture.key).remove();

                assert_eq!(MonitorRef::new(&fixture.core, fixture.key).fire_count(b"stale"), 0,);
                assert_eq!(MonitorRef::new(&fixture.core, fixture.key).fire_time(b"stale"), 0,);
            }
            assert!(
                MonitorRef::new(&fixture.core, fixture.key)
                    .with(|_| ())
                    .is_none(),
                "nothing re-registered the set behind the stale key",
            );
        }
    }
}
