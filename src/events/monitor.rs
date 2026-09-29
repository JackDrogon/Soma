use crate::app::server_client::Client;
use crate::app::{
    core::{CoreHandle, CoreState},
    driver::IoContext,
};
pub use crate::format::FormatTree;
use crate::format::format_true;
use crate::mux::model::{ClientKey, ModelRegistry, MonitorKey, PaneKey, SessionKey, WinLinkKey, WindowKey};
pub use crate::mux::session::Session;
use crate::mux::session::{session_add_ref, session_remove_ref};

use crate::mux::{PaneId, WindowId};
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use bstr::{BStr, BString, ByteSlice};
use std::{mem, ptr};

use crate::platform::bytes::c_string_bytes;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

// This domain's allocation-failure policy, kept where the rest of the events
// domain keeps it so a refused monitor allocation ends the way a refused sink
// allocation does.
use super::{events_out_of_memory, events_own};

/// Resolves one monitor relation without letting a registry reference escape.
fn monitor_lookup<K, T>(
    model: CoreHandle,
    key: Option<K>,
    find: impl FnOnce(&ModelRegistry, K) -> Option<&T>,
) -> *mut T {
    let Some(key) = key else {
        return ptr::null_mut();
    };
    // SAFETY: monitor sets cannot outlive their role core, and changes only
    // borrow that same handle while their registered monitor callback runs.
    unsafe {
        model.with_registry(|registry| match find(registry, key) {
            Some(object) => ptr::from_ref(object).cast_mut(),
            None => ptr::null_mut(),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct MonitorTargetKind(pub u32);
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
/// One client's or session's subscriptions, and the timer that checks them.
///
/// Outside this file a set is named by its [`MonitorKey`]; what it owns and
/// where it lives are this file's business. [`ModelRegistry`] holds the `Box`,
/// and [`monitor_destroy`] is the only way to get it back.
///
/// [`ModelRegistry`]: crate::mux::model::ModelRegistry
pub struct MonitorSet {
    client: Option<ClientKey>,
    session: Option<SessionKey>,
    cb: Rc<dyn for<'a> Fn(&'a CoreState, &MonitorChange)>,
    items: MonitorItems,
    pub(crate) deadline_order: DeadlineDispatchOrder,
    pub generation: u32,
}

#[derive(Clone, Copy)]
struct MonitorRef {
    core: CoreHandle,
    key: MonitorKey,
}

impl MonitorRef {
    const fn new(core: CoreHandle, key: MonitorKey) -> Self {
        Self {
            core,
            key,
        }
    }

    /// Borrows this registered set for a non-reentrant state change.
    fn with<R>(self, use_monitor: impl FnOnce(&mut MonitorSet) -> R) -> Option<R> {
        // SAFETY: the role thread owns the registry. Callers finish this closure
        // before format expansion, callbacks, destruction, or any other re-entry.
        unsafe {
            self.core
                .with_registry(|registry| {
                    registry
                        .monitor_mut(self.key)
                        .map(use_monitor)
                })
        }
    }
}

/// One subscription: what to expand, where to expand it, and what it last
/// reported.
struct MonitorItem {
    name: BString,
    format: BString,
    r#type: MonitorTargetKind,
    id: i32,
    flags: i32,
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

pub const MONITOR_NOTIFY_INITIAL: i32 = 0x1;
pub const MONITOR_NOTIFY_TRUE: i32 = 0x2;
pub const FORMAT_NOJOBS: i32 = 0x4;

fn monitor_context(monitor: MonitorRef) -> Option<MonitorContext> {
    let core = monitor.core;
    let (client, retained_session) = monitor.with(|monitor| (monitor.client, monitor.session))?;
    let session = if let Some(client_key) = client {
        // SAFETY: no callback runs between this lookup and copying the session key.
        // A stale key is rejected by the live-session check below.
        unsafe {
            core.with_registry(|registry| {
                registry
                    .client(client_key)?
                    .session_key()
            })?
        }
    } else if let Some(session_key) = retained_session {
        session_key
    } else {
        // SAFETY: the lookup returns a key value and keeps no registry borrow.
        unsafe { core.with_registry(|registry| registry.first_session_key())? }
    };

    // A retained session can remain allocated after it stops being a public
    // session. C checked its id index here, so the keyed form does the same.
    unsafe {
        core.with_registry(|registry| {
            let stored = registry.session(session)?;
            (registry.session_key_by_id(stored.id) == Some(session)).then_some(MonitorContext {
                client,
                session,
            })
        })
    }
}

fn monitor_create_formats(
    core: CoreHandle,
    context: MonitorContext,
    winlink: Option<WinLinkKey>,
    pane: Option<PaneKey>,
) -> Box<FormatTree> {
    let client = monitor_lookup(core, context.client, ModelRegistry::client);
    let session = monitor_lookup(core, Some(context.session), ModelRegistry::session);
    let winlink = monitor_lookup(core, winlink, ModelRegistry::winlink);
    let pane = monitor_lookup(core, pane, ModelRegistry::pane);
    let mut tree = unsafe { FormatTree::new_no_jobs(core, ptr::null_mut(), None, 0, FORMAT_NOJOBS) };
    unsafe { tree.defaults(client, session, winlink, pane) };
    tree
}

fn monitor_expand(
    core: CoreHandle,
    context: MonitorContext,
    winlink: Option<WinLinkKey>,
    pane: Option<PaneKey>,
    format: &[u8],
) -> BString {
    monitor_create_formats(core, context, winlink, pane).expand(format)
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
                    .try_reserve(1)
                    .unwrap_or_else(|_| events_out_of_memory(size_of::<MonitorTarget>()));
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
                    .try_reserve(1)
                    .unwrap_or_else(|_| events_out_of_memory(size_of::<MonitorItem>()));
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

fn monitor_next_item(
    monitor: MonitorRef,
    name: Option<&[u8]>,
    accepts: impl Fn(MonitorTargetKind) -> bool,
) -> Option<MonitorSubscription> {
    monitor.with(|monitor| {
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

fn monitor_for_each_item(
    monitor: MonitorRef,
    accepts: impl Fn(MonitorTargetKind) -> bool + Copy,
    mut use_item: impl FnMut(MonitorSubscription),
) {
    let mut previous: Option<BString> = None;
    while let Some(item) = monitor_next_item(
        monitor,
        previous
            .as_ref()
            .map(|name| name.as_slice()),
        accepts,
    ) {
        previous = Some(Clone::clone(&item.name));
        use_item(item);
    }
}

fn monitor_check_value(
    monitor: MonitorRef,
    name: &[u8],
    observation: MonitorObservation,
    target: MonitorReportTarget,
    value: BString,
) {
    let core = monitor.core;
    let core_state = unsafe { core.state() };
    let fire_time = core_state.with_server_state(|state| state.current_time());
    let report = monitor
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
            if previous.is_none() && flags & MONITOR_NOTIFY_INITIAL == 0 {
                return None;
            }
            if flags & MONITOR_NOTIFY_TRUE != 0 && !format_true(current) {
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
        callback(core_state, &change);
    }
}

#[derive(Clone, Copy)]
struct MonitorLink {
    key: WinLinkKey,
    window: WindowKey,
    index: u32,
}

fn monitor_link(core: CoreHandle, key: WinLinkKey, session: SessionKey) -> Option<MonitorLink> {
    let link = monitor_lookup(core, Some(key), ModelRegistry::winlink);
    // SAFETY: only keys and scalar values leave this non-reentrant lookup.
    unsafe {
        let link = link.as_ref()?;
        let link_session = link.session_key()?;
        if link_session != session {
            return None;
        }
        let window = link.window_key()?;
        Some(MonitorLink {
            key,
            window,
            index: link.idx as u32,
        })
    }
}

fn monitor_session_links(core: CoreHandle, session: SessionKey) -> Option<Vec<WinLinkKey>> {
    // SAFETY: copying keys ends the registry borrow before any format expansion or callback.
    unsafe { core.with_registry(|registry| registry.session_winlink_keys(session)) }
}

fn monitor_window_links(core: CoreHandle, window: WindowKey) -> Option<Vec<WinLinkKey>> {
    // SAFETY: copying keys ends the registry borrow before any format expansion or callback.
    unsafe {
        core.with_registry(|registry| {
            let window = registry.window_storage(window)?;
            Some(Clone::clone(&window.winlinks))
        })
    }
}

fn monitor_window_panes(core: CoreHandle, window: WindowKey) -> Option<Vec<PaneKey>> {
    // SAFETY: copying keys ends the registry borrow before any format expansion or callback.
    unsafe { core.with_registry(|registry| registry.window_pane_keys(window)) }
}

fn monitor_pane(core: CoreHandle, key: PaneKey) -> Option<(u32, WindowKey)> {
    let pane = monitor_lookup(core, Some(key), ModelRegistry::pane);
    // SAFETY: no callback runs while these scalar values and keys are copied.
    unsafe {
        let pane = pane.as_ref()?;
        if crate::mux::window::window_pane_fd(ptr::from_ref(pane).cast_mut()).is_none() {
            return None;
        }
        let window = pane.window_key()?;
        Some((
            pane.id
                .get(),
            window,
        ))
    }
}

fn monitor_window(core: CoreHandle, key: WindowKey) -> Option<u32> {
    // SAFETY: only the public id value leaves this registry borrow.
    unsafe {
        core.with_registry(|registry| {
            let window = registry.window_storage(key)?;
            Some(
                window
                    .id
                    .get(),
            )
        })
    }
}

fn monitor_check_session(monitor: MonitorRef, item: &MonitorSubscription) {
    let Some(context) = monitor_context(monitor) else {
        return;
    };
    let value = monitor_expand(monitor.core, context, None, None, &item.format);
    monitor_check_value(
        monitor,
        &item.name,
        MonitorObservation::Session,
        (Some(context.session), None, None),
        value,
    );
}

fn monitor_check_item(
    monitor: MonitorRef,
    item: &MonitorSubscription,
    context: MonitorContext,
    link: MonitorLink,
    entity: MonitorEntity,
    generation: Option<u32>,
) {
    let (observation, pane) = match entity {
        MonitorEntity::Pane(pane) => {
            let Some((pane_id, pane_window)) = monitor_pane(monitor.core, pane) else {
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
            let Some(window_id) = monitor_window(monitor.core, link.window) else {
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
    let value = monitor_expand(monitor.core, context, Some(link.key), pane, &item.format);
    let target = (Some(context.session), Some(link.key), pane);
    monitor_check_value(monitor, &item.name, observation, target, value);
}

fn monitor_check_pane(monitor: MonitorRef, item: &MonitorSubscription) {
    let core = monitor.core;
    if item.id < 0 {
        return;
    }
    let pane_id = PaneId::new(item.id as u32);
    let Some(pane_key) = (unsafe { core.with_registry(|registry| registry.pane_key_by_id(pane_id)) }) else {
        return;
    };
    let Some((_, window_key)) = monitor_pane(core, pane_key) else {
        return;
    };
    let Some(links) = monitor_window_links(core, window_key) else {
        return;
    };
    for link_key in links {
        let Some(context) = monitor_context(monitor) else {
            return;
        };
        let Some(link) = monitor_link(core, link_key, context.session) else {
            continue;
        };
        monitor_check_item(monitor, item, context, link, MonitorEntity::Pane(pane_key), None);
    }
}

fn monitor_check_window(monitor: MonitorRef, item: &MonitorSubscription) {
    let core = monitor.core;
    if item.id < 0 {
        return;
    }
    let window_id = WindowId::new(item.id as u32);
    let Some(window_key) = (unsafe { core.with_registry(|registry| registry.window_key_by_id(window_id)) })
    else {
        return;
    };
    if monitor_window(core, window_key).is_none() {
        return;
    }
    let Some(links) = monitor_window_links(core, window_key) else {
        return;
    };
    for link_key in links {
        let Some(context) = monitor_context(monitor) else {
            return;
        };
        let Some(link) = monitor_link(core, link_key, context.session) else {
            continue;
        };
        monitor_check_item(monitor, item, context, link, MonitorEntity::Window, None);
    }
}

fn monitor_check_sessions(monitor: MonitorRef) {
    monitor_for_each_item(
        monitor,
        |kind| kind == MonitorTargetKind::MONITOR_SESSION,
        |item| {
            monitor_check_session(monitor, &item);
        },
    );
}

fn monitor_check_panes_windows(monitor: MonitorRef) {
    let accepts = |kind| kind == MonitorTargetKind::MONITOR_PANE || kind == MonitorTargetKind::MONITOR_WINDOW;
    monitor_for_each_item(monitor, accepts, |item| match item.r#type {
        MonitorTargetKind::MONITOR_PANE => monitor_check_pane(monitor, &item),
        MonitorTargetKind::MONITOR_WINDOW => monitor_check_window(monitor, &item),
        _ => unreachable!(),
    });
}
/// The scan every all-panes and all-windows subscription is stamped with next.
///
/// A long-lived all-panes/all-windows monitor can exhaust u32 scans; zero is
/// reserved for targets that no scan has reached yet.
fn monitor_next_generation(monitor: MonitorRef) -> Option<u32> {
    monitor.with(|monitor| {
        // A set may scan more than u32 times; zero remains the unseen marker.
        let generation = monitor.generation;
        monitor.generation = generation.wrapping_add(1);
        if monitor.generation == 0 {
            monitor.generation = 1;
        }
        monitor.generation
    })
}

fn monitor_sweep(monitor: MonitorRef, item: MonitorSubscription, generation: u32) {
    monitor.with(|monitor| {
        let items = &mut monitor.items;
        let Some(current) = items.find(&item.name) else {
            return;
        };
        match item.r#type {
            MonitorTargetKind::MONITOR_ALL_PANES => MonitorTargets::sweep(&mut current.panes, generation),
            MonitorTargetKind::MONITOR_ALL_WINDOWS => MonitorTargets::sweep(&mut current.windows, generation),
            _ => unreachable!(),
        }
    });
}

fn monitor_check_all(monitor: MonitorRef, kind: MonitorTargetKind) {
    let core = monitor.core;
    let Some(context) = monitor_context(monitor) else {
        return;
    };
    let Some(generation) = monitor_next_generation(monitor) else {
        return;
    };
    let Some(links) = monitor_session_links(core, context.session) else {
        return;
    };
    for link_key in links {
        let Some(link) = monitor_link(core, link_key, context.session) else {
            continue;
        };
        match kind {
            MonitorTargetKind::MONITOR_ALL_PANES => {
                let Some(panes) = monitor_window_panes(core, link.window) else {
                    continue;
                };
                for pane_key in panes {
                    monitor_for_each_item(
                        monitor,
                        |candidate| candidate == kind,
                        |item| {
                            let Some(context) = monitor_context(monitor) else {
                                return;
                            };
                            let Some(link) = monitor_link(core, link_key, context.session) else {
                                return;
                            };
                            monitor_check_item(
                                monitor,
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
                monitor_for_each_item(
                    monitor,
                    |candidate| candidate == kind,
                    |item| {
                        let Some(context) = monitor_context(monitor) else {
                            return;
                        };
                        let Some(link) = monitor_link(core, link_key, context.session) else {
                            return;
                        };
                        monitor_check_item(
                            monitor,
                            &item,
                            context,
                            link,
                            MonitorEntity::Window,
                            Some(generation),
                        );
                    },
                );
            }
            _ => unreachable!(),
        }
    }
    monitor_for_each_item(
        monitor,
        |candidate| candidate == kind,
        |item| {
            monitor_sweep(monitor, item, generation);
        },
    );
}

fn monitor_arm(monitor: MonitorRef) {
    let core = monitor.core;
    let owner = DeadlineOwner::Monitor(monitor.key);
    // SAFETY: the monitor key and its deadline belong to this role core.
    if unsafe { core.is_armed(owner, DeadlineKind::MonitorSubscriptions) } {
        return;
    }
    let Some(order) = monitor.with(|monitor| monitor.deadline_order) else {
        return;
    };
    unsafe {
        core.try_arm(owner, DeadlineKind::MonitorSubscriptions, order, Instant::now() + Duration::from_secs(1))
    }
    .unwrap_or_else(|_| crate::fatalx!("out of memory"));
}

fn monitor_timer(monitor: MonitorRef) {
    crate::log_debug!("monitor_timer: timer fired");
    monitor_arm(monitor);
    if monitor_context(monitor).is_none() {
        return;
    }
    let kinds = monitor.with(|monitor| {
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
        monitor_check_sessions(monitor);
    }
    monitor_check_panes_windows(monitor);
    if have_all_panes {
        monitor_check_all(monitor, MonitorTargetKind::MONITOR_ALL_PANES);
    }
    if have_all_windows {
        monitor_check_all(monitor, MonitorTargetKind::MONITOR_ALL_WINDOWS);
    }
}
unsafe fn monitor_create(
    core: CoreHandle,
    client: Option<ClientKey>,
    session: Option<SessionKey>,
    cb: impl for<'a> Fn(&'a CoreState, &MonitorChange) + 'static,
) -> MonitorKey {
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| crate::fatalx!("monitor deadline order exhausted"));
    let callback_size = size_of_val(&cb);
    let cb: Rc<dyn for<'a> Fn(&'a CoreState, &MonitorChange)> =
        Rc::try_new(cb).unwrap_or_else(|_| events_out_of_memory(callback_size));
    let owner = Box::try_new(MonitorSet {
        client,
        session,
        cb,
        items: MonitorItems::default(),
        deadline_order,
        generation: 0,
    })
    .unwrap_or_else(|_| events_out_of_memory(size_of::<MonitorSet>()));
    core.with_registry(|registry| {
        registry
            .try_insert_monitor(owner)
            .unwrap_or_else(|_| crate::fatalx!("monitor registry full"))
    })
}
pub(crate) unsafe fn monitor_create_client(
    c: *mut Client,
    cb: impl for<'a> Fn(&'a CoreState, &MonitorChange) + 'static,
) -> MonitorKey {
    let core = (*c)
        .core_handle
        .expect("monitor client missing core handle");
    let key = (*c)
        .model_key
        .expect("monitor client missing model key");
    monitor_create(core, Some(key), None, cb)
}
pub(crate) unsafe fn monitor_create_session(
    s: *mut Session,
    core: CoreHandle,
    cb: impl for<'a> Fn(&'a CoreState, &MonitorChange) + 'static,
) -> MonitorKey {
    let session = s
        .as_ref()
        .and_then(|session| session.key);
    if !s.is_null() {
        session_add_ref(s, b"monitor_create_session\0".as_ptr() as *const ::core::ffi::c_char);
    }
    monitor_create(core, None, session, cb)
}
/// Releases the set `key` names; a key that has already been destroyed is
/// nothing left to do.
pub(crate) unsafe fn monitor_destroy(core: CoreHandle, key: MonitorKey) {
    core.remove_deadline_owner(DeadlineOwner::Monitor(key));
    // The registry borrow ends here: what follows releases the session
    // reference this set held, which reaches the registry again.
    let Some(mut owner) = core.with_registry(|registry| registry.remove_monitor(key)) else {
        return;
    };
    // The subscriptions go before the set that held them; dropping each
    // releases the targets it observed and the values it remembered.
    drop(
        owner
            .items
            .take_all(),
    );
    let session = monitor_lookup(core, owner.session, ModelRegistry::session);
    if !session.is_null() {
        session_remove_ref(session, b"monitor_destroy\0".as_ptr() as *const ::core::ffi::c_char);
    }
    drop(owner);
}

pub(crate) fn monitor_handle_deadline(io: &mut IoContext<'_>, due: DueDeadline) {
    let DeadlineOwner::Monitor(key) = due.owner else {
        return;
    };
    if due.kind != DeadlineKind::MonitorSubscriptions {
        return;
    }
    let core = io.core_handle();
    monitor_timer(MonitorRef::new(core, key));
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

pub(crate) fn monitor_add(
    core: CoreHandle,
    key: MonitorKey,
    name: &[u8],
    r#type: MonitorTargetKind,
    id: i32,
    format: &[u8],
    flags: i32,
) {
    let item = MonitorItem {
        name: events_own(name),
        format: events_own(format),
        r#type,
        id,
        flags,
        last: None,
        panes: MonitorTargets::default(),
        windows: MonitorTargets::default(),
        fire_count: 0,
        fire_time: 0,
    };
    if MonitorRef::new(core, key)
        .with(|monitor| {
            monitor
                .items
                .replace(item)
        })
        .is_some()
    {
        monitor_arm(MonitorRef::new(core, key));
    }
}
pub(crate) fn monitor_remove(core: CoreHandle, key: MonitorKey, name: &[u8]) {
    let empty = MonitorRef::new(core, key).with(|monitor| {
        monitor
            .items
            .forget(c_string_bytes(name));
        monitor
            .items
            .is_empty()
    });
    if empty == Some(true) {
        // SAFETY: the monitor key and its deadline belong to this role core.
        unsafe { core.disarm(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions) };
    }
}
pub(crate) fn monitor_get_fire_count(core: CoreHandle, key: MonitorKey, name: &[u8]) -> u32 {
    MonitorRef::new(core, key)
        .with(|monitor| {
            monitor
                .items
                .find(c_string_bytes(name))
                .map_or(0, |item| item.fire_count)
        })
        .unwrap_or(0)
}
pub(crate) fn monitor_get_fire_time(core: CoreHandle, key: MonitorKey, name: &[u8]) -> i64 {
    MonitorRef::new(core, key)
        .with(|monitor| {
            monitor
                .items
                .find(c_string_bytes(name))
                .map_or(0, |item| item.fire_time)
        })
        .unwrap_or(0)
}
#[cfg(test)]
mod tests {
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

        use std::ffi::CStr;

        use crate::app::core::CoreState;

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
                flags: 0,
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

        fn record_report(change: &MonitorChange, reports: *mut Vec<Report>) {
            // SAFETY: the fixture owns the report vector until after the monitor is destroyed.
            let reports = unsafe { &mut *reports };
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
            core: Box<CoreState>,
            reports: Box<Vec<Report>>,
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
                let core = Box::new(CoreState::new());
                let expected_core = core.handle();
                let mut reports = Box::new(Vec::new());
                let key = unsafe {
                    monitor_create_session(ptr::null_mut(), core.handle(), {
                        let reports = &raw mut *reports;
                        move |core, change| {
                            assert_eq!(core.handle(), expected_core);
                            record_report(change, reports);
                        }
                    })
                };
                Self {
                    core,
                    reports,
                    key,
                    destroyed: false,
                    runtime,
                }
            }

            fn handle(&self) -> crate::app::core::CoreHandle {
                self.core
                    .handle()
            }

            /// The set the fixture's key names, which the cases reach into to read the
            /// state `monitor.rs` keeps privately.
            fn set(&self) -> *mut MonitorSet {
                MonitorRef::new(self.handle(), self.key)
                    .with(|monitor| ptr::from_mut(monitor))
                    .expect("the fixture's monitor is still registered")
            }

            fn add(&mut self, name: &CStr, flags: core::ffi::c_int) -> *mut MonitorItem {
                let _entered = self
                    .runtime
                    .enter();
                monitor_add(
                    self.handle(),
                    self.key,
                    name.to_bytes(),
                    MonitorTargetKind::MONITOR_SESSION,
                    -1,
                    b"#{session_name}",
                    flags,
                );
                unsafe {
                    ptr::from_mut(
                        (*self.set())
                            .items
                            .find(name.to_bytes())
                            .expect("monitor_add registered the subscription"),
                    )
                }
            }

            /// Releases the set early, the way a client's teardown does, so a case can
            /// go on to use the key it left behind.
            fn destroy(&mut self) {
                unsafe { monitor_destroy(self.handle(), self.key) };
                self.destroyed = true;
            }

            unsafe fn check(&mut self, item: *mut MonitorItem, value: &[u8]) {
                let name = (*item)
                    .name
                    .clone();
                monitor_check_value(
                    MonitorRef::new(self.handle(), self.key),
                    &name,
                    MonitorObservation::Session,
                    (None, None, None),
                    BString::from(value),
                );
            }
        }

        impl Drop for MonitorFixture {
            fn drop(&mut self) {
                if !self.destroyed {
                    unsafe { monitor_destroy(self.handle(), self.key) };
                }
            }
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
            let first = ptr::from_mut(targets.observe(key(1, 0)));
            unsafe {
                (*first).last = Some(
                    b"on"
                        .as_slice()
                        .into(),
                )
            };

            let again = ptr::from_mut(targets.observe(key(1, 0)));

            assert_eq!(again, first, "a target keeps the address its value lives at");
            assert_eq!(
                unsafe {
                    (*again)
                        .last
                        .as_ref()
                        .map(|last| last.as_slice())
                },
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
            let item = fixture.add(c"quiet", 0);

            unsafe {
                fixture.check(item, b"before");
                fixture.check(item, b"before");
                fixture.check(item, b"after");
            }

            assert_eq!(
                fixture
                    .reports
                    .as_slice(),
                [Report {
                    name: b"quiet".to_vec(),
                    value: b"after".to_vec(),
                    last: Some(b"before".to_vec()),
                }],
                "the callback must read both current and previous bytes before either is released",
            );
            assert_eq!(monitor_get_fire_count(fixture.handle(), fixture.key, b"quiet"), 1,);
        }

        #[test]
        fn initial_and_true_flags_filter_reports_but_keep_the_latest_value() {
            let mut fixture = MonitorFixture::new();
            let item = fixture.add(c"truth", MONITOR_NOTIFY_INITIAL | MONITOR_NOTIFY_TRUE);

            unsafe {
                fixture.check(item, b"0");
                fixture.check(item, b"1");
                fixture.check(item, b"1");
                fixture.check(item, b"0");
                fixture.check(item, b"1");
            }

            assert_eq!(
                fixture
                    .reports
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
                "false values are remembered even when MONITOR_NOTIFY_TRUE suppresses their reports",
            );

            let initial = fixture.add(c"initial", MONITOR_NOTIFY_INITIAL);
            unsafe { fixture.check(initial, b"first") };
            assert_eq!(
                fixture
                    .reports
                    .last(),
                Some(&Report {
                    name: b"initial".to_vec(),
                    value: b"first".to_vec(),
                    last: None,
                }),
                "MONITOR_NOTIFY_INITIAL reports the first observed value with no previous bytes",
            );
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
            let handle = core.handle();
            let key_slot = Rc::new(Cell::new(None));
            let callback_key = Rc::clone(&key_slot);
            let key = unsafe {
                monitor_create_session(ptr::null_mut(), handle, move |_, _| {
                    monitor_remove(
                        handle,
                        callback_key
                            .get()
                            .expect("monitor key was installed"),
                        b"self",
                    );
                })
            };
            key_slot.set(Some(key));
            monitor_add(
                handle,
                key,
                b"self",
                MonitorTargetKind::MONITOR_SESSION,
                -1,
                b"value",
                MONITOR_NOTIFY_INITIAL,
            );

            monitor_check_value(
                MonitorRef::new(handle, key),
                b"self",
                MonitorObservation::Session,
                (None, None, None),
                BString::from(b"changed"),
            );

            assert_eq!(monitor_get_fire_count(handle, key, b"self"), 0);
            assert!(
                MonitorRef::new(handle, key)
                    .with(|monitor| monitor
                        .items
                        .is_empty())
                    .unwrap()
            );
            unsafe { monitor_destroy(handle, key) };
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
            let handle = core.handle();
            let key_slot = Rc::new(Cell::new(None));
            let callback_key = Rc::clone(&key_slot);
            let key = unsafe {
                monitor_create_session(ptr::null_mut(), handle, move |_, _| {
                    monitor_destroy(
                        handle,
                        callback_key
                            .get()
                            .expect("monitor key was installed"),
                    );
                })
            };
            key_slot.set(Some(key));
            monitor_add(
                handle,
                key,
                b"self",
                MonitorTargetKind::MONITOR_SESSION,
                -1,
                b"value",
                MONITOR_NOTIFY_INITIAL,
            );

            monitor_check_value(
                MonitorRef::new(handle, key),
                b"self",
                MonitorObservation::Session,
                (None, None, None),
                BString::from(b"changed"),
            );

            assert!(
                MonitorRef::new(handle, key)
                    .with(|_| ())
                    .is_none()
            );
        }

        #[test]
        fn monitor_add_replacement_and_remove_reset_then_drop_subscription_state() {
            let mut fixture = MonitorFixture::new();
            let original = fixture.add(c"replace", MONITOR_NOTIFY_INITIAL);
            unsafe {
                fixture.check(original, b"old");
                let target = (*original)
                    .panes
                    .observe(key(9, 2));
                target.last = Some(
                    b"target-old"
                        .as_slice()
                        .into(),
                );
            }

            let replacement = fixture.add(c"replace", 0);

            assert_eq!(unsafe { (*replacement).fire_count }, 0);
            assert!(unsafe {
                (*replacement)
                    .last
                    .is_none()
            });
            assert!(unsafe {
                (*replacement)
                    .panes
                    .entries
                    .is_empty()
            });
            assert_eq!(
                walked_names(unsafe { &mut *(&raw mut (*fixture.set()).items) }),
                [b"replace".to_vec()],
                "replacement keeps one registry entry and none of the dropped item's state",
            );

            monitor_remove(fixture.handle(), fixture.key, b"replace");
            assert!(unsafe {
                (*fixture.set())
                    .items
                    .is_empty()
            });
            assert_eq!(
                monitor_get_fire_count(fixture.handle(), fixture.key, b"replace"),
                0,
                "a removed subscription is no longer queryable",
            );
        }

        #[test]
        fn target_sweep_forgets_values_across_the_nonzero_generation_boundary() {
            let mut fixture = MonitorFixture::new();
            let item = fixture.add(c"targets", MONITOR_NOTIFY_INITIAL);
            unsafe {
                (*item).r#type = MonitorTargetKind::MONITOR_ALL_PANES;
                (*fixture.set()).generation = u32::MAX;
                let monitor = MonitorRef::new(fixture.handle(), fixture.key);
                let generation = monitor_next_generation(monitor).expect("the monitor exists");
                assert_eq!(generation, 1, "zero is reserved for an unseen target");

                let current = (*item)
                    .panes
                    .observe(key(1, 0));
                current.generation = generation;
                monitor_check_value(
                    monitor,
                    b"targets",
                    MonitorObservation::Pane(key(1, 0), Some(generation)),
                    (None, None, None),
                    BString::from(b"remembered".as_slice()),
                );
                let stale = (*item)
                    .panes
                    .observe(key(2, 0));
                stale.generation = u32::MAX;

                (*item)
                    .panes
                    .sweep(generation);
                assert_eq!(
                    (*item)
                        .panes
                        .entries
                        .len(),
                    1
                );
                assert_eq!(
                    (&(*item)
                        .panes
                        .entries)[0]
                        .last
                        .as_ref()
                        .map(|last| last.as_slice()),
                    Some(b"remembered".as_slice()),
                );

                let next = monitor_next_generation(monitor).expect("the monitor exists");
                (*item)
                    .panes
                    .sweep(next);
                assert!(
                    (*item)
                        .panes
                        .entries
                        .is_empty()
                );
                let observed_again = (*item)
                    .panes
                    .observe(key(1, 0));
                assert!(
                    observed_again
                        .last
                        .is_none(),
                    "a target reappearing after sweep must not inherit the dropped value",
                );
            }
        }

        /// The deadline a set arms while it has subscriptions.
        fn subscriptions_armed(fixture: &MonitorFixture) -> bool {
            unsafe {
                fixture
                    .handle()
                    .is_armed(DeadlineOwner::Monitor(fixture.key), DeadlineKind::MonitorSubscriptions)
            }
        }

        #[test]
        fn a_subscribed_set_arms_its_timer_and_an_emptied_one_gives_it_back() {
            let mut fixture = MonitorFixture::new();
            assert!(!subscriptions_armed(&fixture), "an empty set arms nothing");

            fixture.add(c"armed", 0);
            assert!(subscriptions_armed(&fixture));

            monitor_remove(fixture.handle(), fixture.key, b"armed");
            assert!(!subscriptions_armed(&fixture), "the last subscription leaving is what disarms the timer",);
        }

        #[test]
        fn destroying_a_set_releases_its_registry_entry_and_its_deadline() {
            let mut fixture = MonitorFixture::new();
            fixture.add(c"doomed", 0);
            assert!(subscriptions_armed(&fixture));

            fixture.destroy();

            assert!(
                MonitorRef::new(fixture.handle(), fixture.key)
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
            fixture.add(c"stale", MONITOR_NOTIFY_INITIAL);
            fixture.destroy();

            // Owners tear their monitor down while their own teardown is still
            // running, so the key they hold outlives the set it named.
            unsafe {
                monitor_add(
                    fixture.handle(),
                    fixture.key,
                    b"stale",
                    MonitorTargetKind::MONITOR_SESSION,
                    -1,
                    b"#{session_name}",
                    0,
                );
                monitor_remove(fixture.handle(), fixture.key, b"stale");
                monitor_destroy(fixture.handle(), fixture.key);

                assert_eq!(monitor_get_fire_count(fixture.handle(), fixture.key, b"stale"), 0,);
                assert_eq!(monitor_get_fire_time(fixture.handle(), fixture.key, b"stale"), 0,);
            }
            assert!(
                MonitorRef::new(fixture.handle(), fixture.key)
                    .with(|_| ())
                    .is_none(),
                "nothing re-registered the set behind the stale key",
            );
        }

        mod monitor_allocation {
            // Process-level proofs for refused monitor registry allocations.
            //
            // The shared interposer refuses the actual first reservation made by an empty
            // item or target `Vec`. Each child arms immediately before the production
            // operation, so an exit through `fatal` proves the native container keeps the
            // old `xcalloc` failure policy rather than reaching Rust's aborting allocator.

            use std::mem::size_of;
            use std::path::Path;
            use std::process::Output;

            use crate::app::core::CoreState;
            use crate::app::log::{log_add_level, log_open};
            use crate::platform::alloc_failure_harness::{
                arm_interposer, assert_timestamped_fatal, child_log, compile_interposer, new_run_root, run_child,
            };

            use super::super::super::*;

            const CHILD_ENV: &str = "SOMA_EVENTS_MONITOR_ALLOC_FAILURE_CHILD";
            const LOG_PREFIX: &str = "tmux-events-monitor-allocation-";
            const PROCEEDED: &str = "proceeded";

            #[derive(Clone, Copy)]
            enum Site {
                ItemRoom,
                TargetRoom,
            }

            const SITES: [Site; 2] = [Site::ItemRoom, Site::TargetRoom];

            impl Site {
                fn case(self) -> &'static str {
                    match self {
                        Self::ItemRoom => "item-room",
                        Self::TargetRoom => "target-room",
                    }
                }

                fn child_test(self) -> &'static str {
                    match self {
                        Self::ItemRoom => concat!(
                            "events::monitor::tests::monitor_registry::monitor_allocation::",
                            "item_room_child"
                        ),
                        Self::TargetRoom => concat!(
                            "events::monitor::tests::monitor_registry::monitor_allocation::",
                            "target_room_child"
                        ),
                    }
                }

                fn fail_size(self) -> usize {
                    match self {
                        Self::ItemRoom => first_reservation_size::<MonitorItem>(),
                        Self::TargetRoom => first_reservation_size::<MonitorTarget>(),
                    }
                }

                fn diagnostic_size(self) -> usize {
                    match self {
                        Self::ItemRoom => size_of::<MonitorItem>(),
                        Self::TargetRoom => size_of::<MonitorTarget>(),
                    }
                }
            }

            fn first_reservation_size<T>() -> usize {
                let mut probe = Vec::<T>::new();
                probe
                    .try_reserve(1)
                    .expect("probe reserve for an empty monitor container");
                probe
                    .capacity()
                    .checked_mul(size_of::<T>())
                    .expect("monitor container reservation size overflow")
            }

            #[test]
            fn item_container_allocation_failure_exits_one_without_abort() {
                prove_fatal(Site::ItemRoom);
            }

            #[test]
            fn target_container_allocation_failure_exits_one_without_abort() {
                prove_fatal(Site::TargetRoom);
            }

            #[test]
            fn monitor_container_paths_proceed_without_injected_failure() {
                for site in SITES {
                    let run_root = new_run_root(&format!("events-monitor-control-{}", site.case()));
                    let output = spawn(&run_root, site, None);
                    let log = child_log(&run_root, LOG_PREFIX);

                    assert_eq!(
                        output
                            .status
                            .code(),
                        Some(0),
                        "{} control child failed: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                        site.case(),
                        output.status,
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr),
                    );
                    assert!(
                        !log.contains("fatal:"),
                        "{} control child reported an uninjected fatal:\n{log}",
                        site.case(),
                    );
                    assert!(
                        run_root
                            .join(PROCEEDED)
                            .is_file(),
                        "{} control did not finish the production path",
                        site.case(),
                    );
                    std::fs::remove_dir_all(&run_root)
                        .expect("failed to clean monitor allocation control directory");
                }
            }

            fn prove_fatal(site: Site) {
                let run_root = new_run_root(&format!("events-monitor-{}", site.case()));
                let preload = compile_interposer(&run_root);
                let output = spawn(&run_root, site, Some(&preload));
                let log = child_log(&run_root, LOG_PREFIX);

                assert_eq!(
                    output
                        .status
                        .code(),
                    Some(1),
                    "{} refusal did not exit 1: {}\nstdout:\n{}\nstderr:\n{}\nlog:\n{log}",
                    site.case(),
                    output.status,
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr),
                );
                let stderr = String::from_utf8_lossy(&output.stderr);
                assert!(
                    !stderr.contains("memory allocation of"),
                    "{} aborted in Rust's allocator instead of exiting through fatal:\n{stderr}",
                    site.case(),
                );
                assert_timestamped_fatal(
                    &log,
                    &format!(
                        "fatal: Cannot allocate memory: xcalloc: allocating {} bytes",
                        site.diagnostic_size()
                    ),
                );
                assert!(
                    !run_root
                        .join(PROCEEDED)
                        .exists(),
                    "{} continued after its refused reservation",
                    site.case(),
                );
                std::fs::remove_dir_all(&run_root)
                    .expect("failed to clean monitor allocation failure directory");
            }

            fn spawn(run_root: &Path, site: Site, preload: Option<&Path>) -> Output {
                run_child(run_root, CHILD_ENV, site.child_test(), site.fail_size(), preload)
            }

            fn idle_monitor_cb(_change: &MonitorChange) {}

            fn run_item_site() {
                if std::env::var_os(CHILD_ENV).is_none() {
                    return;
                }
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .build()
                    .expect("monitor allocation runtime");
                let _entered = runtime.enter();
                let core = Box::new(CoreState::new());
                unsafe {
                    log_add_level();
                    log_open(b"events-monitor-allocation");
                    let key = monitor_create_session(ptr::null_mut(), core.handle(), |_, change| {
                        idle_monitor_cb(change)
                    });
                    arm_interposer();
                    monitor_add(
                        core.handle(),
                        key,
                        b"item",
                        MonitorTargetKind::MONITOR_SESSION,
                        -1,
                        b"value",
                        0,
                    );
                    std::fs::write(PROCEEDED, b"1").expect("failed to record item allocation progress");
                    monitor_destroy(core.handle(), key);
                }
            }

            fn run_target_site() {
                if std::env::var_os(CHILD_ENV).is_none() {
                    return;
                }
                log_add_level();
                log_open(b"events-monitor-allocation");
                let mut targets = MonitorTargets::default();
                arm_interposer();
                let _ = targets.observe(MonitorTargetKey {
                    id: 37,
                    idx: 11,
                });
                std::fs::write(PROCEEDED, b"1").expect("failed to record target allocation progress");
            }

            #[test]
            fn item_room_child() {
                run_item_site();
            }

            #[test]
            fn target_room_child() {
                run_target_site();
            }
        }
    }
}
