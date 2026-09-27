use crate::app::server_client::client;
use crate::app::{core::CoreHandle, driver::IoContext};
pub use crate::format::format_tree;
use crate::format::{format_create_no_jobs, format_defaults, format_free, format_true_bytes};
use crate::mux::model::{ModelRegistry, MonitorKey, PaneKey, SessionKey, WinLinkKey};
pub use crate::mux::session::session;
use crate::mux::session::{session_add_ref, session_find_by_id, session_remove_ref, sessions_first};

pub use crate::mux::window::{window, window_pane, winlink};
use crate::mux::window::{
    window_find_by_id, window_pane_find_by_id, window_winlinks_first, window_winlinks_next, winlinks_first,
    winlinks_next,
};
use crate::mux::{PaneId, WindowId};
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};
use bstr::{BStr, BString, ByteSlice};
use std::{mem, ptr};

use crate::app::log::{fatalx, log_debug};
use crate::app::server::current_time;
use crate::platform::bytes::build_c_string_or_fatal;
use crate::platform::libc_bindings::{free, sscanf, strchr, strcmp};
use crate::platform::xmalloc::xstrdup;
use std::rc::Rc;
use std::time::Duration;
use tokio::time::Instant;

// This domain's allocation-failure policy, kept where the rest of the events
// domain keeps it so a refused monitor allocation ends the way a refused sink
// allocation does.
use super::{events_out_of_memory, events_own_bytes, hooks::event_c_bytes};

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

fn monitor_out_of_memory(bytes: usize) -> ! {
    events_out_of_memory(bytes)
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct monitor_type(pub u32);
impl monitor_type {
    pub const MONITOR_SESSION: Self = Self(0);
    pub const MONITOR_PANE: Self = Self(1);
    pub const MONITOR_ALL_PANES: Self = Self(2);
    pub const MONITOR_WINDOW: Self = Self(3);
    pub const MONITOR_ALL_WINDOWS: Self = Self(4);
}
#[derive(Copy, Clone)]
pub struct monitor_change {
    pub name: *const ::core::ffi::c_char,
    pub value: *const ::core::ffi::c_char,
    pub last: *const ::core::ffi::c_char,
    pub client: *mut client,
    model: CoreHandle,
    session: Option<SessionKey>,
    winlink: Option<WinLinkKey>,
    pane: Option<PaneKey>,
}

impl monitor_change {
    fn report_bytes(&self, value: *const ::core::ffi::c_char) -> &BStr {
        // SAFETY: a report owns these C strings for the entire callback.
        unsafe { event_c_bytes!(value) }.as_bstr()
    }

    /// The event name for this report.
    pub(crate) fn name(&self) -> &BStr {
        self.report_bytes(self.name)
    }

    /// The current expanded value.
    pub(crate) fn value(&self) -> &BStr {
        self.report_bytes(self.value)
    }

    /// The previous expanded value, if this is not the first report.
    pub(crate) fn last(&self) -> Option<&BStr> {
        if self
            .last
            .is_null()
        {
            None
        } else {
            Some(self.report_bytes(self.last))
        }
    }

    /// The reported session, or null once its registry storage is released.
    pub(crate) fn session(&self) -> *mut session {
        monitor_lookup(self.model, self.session, ModelRegistry::session)
    }

    fn set_session(&mut self, session: Option<&session>) {
        self.session = session.and_then(|session| session.key);
    }

    /// The reported winlink, or null once it leaves the registry.
    pub(crate) fn winlink(&self) -> *mut winlink {
        monitor_lookup(self.model, self.winlink, ModelRegistry::winlink)
    }

    fn set_winlink(&mut self, winlink: Option<&winlink>) {
        self.winlink = winlink.and_then(|winlink| winlink.key);
    }

    /// The reported pane, or null once it leaves the registry.
    pub(crate) fn pane(&self) -> *mut window_pane {
        monitor_lookup(self.model, self.pane, ModelRegistry::pane)
    }

    fn set_pane(&mut self, pane: Option<&window_pane>) {
        self.pane = pane.and_then(|pane| pane.key);
    }
}
/// One client's or session's subscriptions, and the timer that checks them.
///
/// Outside this file a set is named by its [`MonitorKey`]; what it owns and
/// where it lives are this file's business. [`ModelRegistry`] holds the `Box`,
/// and [`monitor_destroy`] is the only way to get it back.
///
/// [`ModelRegistry`]: crate::mux::model::ModelRegistry
pub struct monitor_set {
    model: CoreHandle,
    pub client: *mut client,
    session: Option<SessionKey>,
    cb: Rc<dyn Fn(*mut monitor_change)>,
    items: MonitorItems,
    pub(crate) deadline_order: DeadlineDispatchOrder,
    pub generation: u32,
}

impl monitor_set {
    /// The retained session, or null once its registry storage is released.
    fn session(&self) -> *mut session {
        monitor_lookup(self.model, self.session, ModelRegistry::session)
    }
}

/// The set `key` names, or `None` once it has been destroyed.
/// The pointer deliberately leaves the registry borrow: a check expands
/// formats and runs the subscriber's callback, and both reach back into the
/// registry, so nothing may still be holding it borrowed when they run.
///
/// A key that no longer resolves is not an error. Owners destroy their set
/// while their own teardown is still unwinding, so every operation here is a
/// no-op once the set is gone.
fn monitor_resolve(core: CoreHandle, key: MonitorKey) -> Option<*mut monitor_set> {
    // SAFETY: the pointer stays in this owner turn, with no registry borrow across callbacks.
    unsafe {
        core.with_registry(|registry| {
            registry
                .monitor_mut(key)
                .map(|ms| &raw mut *ms)
        })
    }
}

/// One subscription: what to expand, where to expand it, and what it last
/// reported.
struct MonitorItem {
    name: BString,
    format: BString,
    r#type: monitor_type,
    id: u32,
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

/// Which pane or window, in which winlink, a value was observed for.
///
/// Upstream kept two trees keyed on `(pane, idx)` and `(window, idx)`. They
/// differed only in the name of the id, so both orders are this one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct MonitorTargetKey {
    id: u32,
    idx: u32,
}

/// One target a subscription is observing.
struct MonitorTarget {
    key: MonitorTargetKey,
    /// Value last reported for this target, absent until the first scan.
    last: Option<BString>,
    /// Scan that last refreshed this target; see [`MonitorTargets::sweep`].
    generation: u32,
}

pub const MONITOR_NOTIFY_INITIAL: i32 = 0x1 as i32;
pub const MONITOR_NOTIFY_TRUE: i32 = 0x2 as i32;
pub const FORMAT_NOJOBS: i32 = 0x4 as i32;
unsafe fn monitor_get_session(mut ms: *mut monitor_set) -> *mut session {
    let monitor = &*ms;
    if !monitor
        .client
        .is_null()
    {
        let client = &*monitor.client;
        return client.session;
    }
    if monitor
        .session
        .is_none()
    {
        return sessions_first();
    }
    let session = monitor.session();
    if session.is_null() || session_find_by_id((*session).id) != session {
        return ptr::null_mut();
    }
    return session;
}
unsafe fn monitor_create_formats(
    mut c: *mut client,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
) -> *mut format_tree {
    let mut ft: *mut format_tree = ptr::null_mut();
    ft = format_create_no_jobs(ptr::null_mut(), ptr::null_mut(), 0 as i32, FORMAT_NOJOBS);
    format_defaults(ft, c, s, wl, wp);
    return ft;
}
/// The targets one subscription is observing, in `(id, idx)` order.
///
/// That order is the one upstream's btree gave the sweep and teardown walks,
/// and keeping the entries sorted also keeps a lookup logarithmic. Each target
/// is boxed so the `last` slot handed to [`monitor_check_value`] keeps its
/// address while the report callback runs.
struct MonitorTargets {
    entries: Vec<Box<MonitorTarget>>,
}

impl MonitorTargets {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// The target for `key`, registering one that has not been seen before.
    ///
    /// The pointer borrows from the registry, which owns the target until the
    /// subscription is dropped or a sweep drops it.
    fn observe(&mut self, key: MonitorTargetKey) -> *mut MonitorTarget {
        let slot = match self
            .entries
            .binary_search_by_key(&key, |target| target.key)
        {
            Ok(slot) => slot,
            Err(slot) => {
                if self
                    .entries
                    .try_reserve(1)
                    .is_err()
                {
                    monitor_out_of_memory(size_of::<Box<MonitorTarget>>());
                }
                let target = Box::try_new(MonitorTarget {
                    key,
                    last: None,
                    generation: 0,
                })
                .unwrap_or_else(|_| monitor_out_of_memory(size_of::<MonitorTarget>()));
                self.entries
                    .insert(slot, target);
                slot
            }
        };
        &raw mut *self.entries[slot]
    }

    /// Drops every target the scan `generation` did not refresh, which is how
    /// the all-panes and all-windows kinds forget what has gone away.
    fn sweep(&mut self, generation: u32) {
        self.entries
            .retain(|target| target.generation == generation);
    }
}

/// The subscriptions one monitor set owns, in name order.
///
/// Upstream keyed the btree on `strcmp` of the name, so the order is
/// bytewise and every walk in this file reads it. Each subscription is boxed so
/// the `*mut MonitorItem` a walk hands on keeps its address for as long as the
/// registry holds it.
struct MonitorItems {
    entries: Vec<Box<MonitorItem>>,
}

impl MonitorItems {
    const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    fn slot(&self, name: &[u8]) -> Result<usize, usize> {
        self.entries
            .binary_search_by(|item| {
                item.name
                    .as_slice()
                    .cmp(name)
            })
    }

    fn find(&mut self, name: &[u8]) -> Option<*mut MonitorItem> {
        let slot = self
            .slot(name)
            .ok()?;
        Some(&raw mut *self.entries[slot])
    }

    /// The subscription in `index` position, in name order.
    ///
    /// Walking by position rather than by borrow leaves the registry free
    /// while a check runs, which is what upstream bought by precomputing the
    /// successor in its safe btree walk.
    fn nth(&mut self, index: usize) -> Option<*mut MonitorItem> {
        self.entries
            .get_mut(index)
            .map(|item| &raw mut **item)
    }

    /// Takes ownership of `item`. A name that is already subscribed loses its
    /// old subscription, which is released here along with everything it
    /// observed.
    fn replace(&mut self, item: Box<MonitorItem>) {
        match self.slot(
            item.name
                .as_slice(),
        ) {
            Ok(slot) => self.entries[slot] = item,
            Err(slot) => {
                if self
                    .entries
                    .try_reserve(1)
                    .is_err()
                {
                    monitor_out_of_memory(size_of::<Box<MonitorItem>>());
                }
                self.entries
                    .insert(slot, item);
            }
        }
    }

    /// Releases the subscription held under `name`, if there is one.
    fn forget(&mut self, name: &[u8]) {
        if let Ok(slot) = self.slot(name) {
            drop(
                self.entries
                    .remove(slot),
            );
        }
    }

    fn is_empty(&self) -> bool {
        self.entries
            .is_empty()
    }

    /// Hands every subscription to the caller and leaves the registry empty,
    /// so teardown can release them before the set around them goes.
    fn take_all(&mut self) -> Vec<Box<MonitorItem>> {
        mem::take(&mut self.entries)
    }
}

/// Runs `body` on every subscription of `ms`, in name order.
unsafe fn monitor_for_each_item(ms: *mut monitor_set, mut body: impl FnMut(*mut MonitorItem)) {
    let mut index = 0;
    while let Some(me) = (*ms)
        .items
        .nth(index)
    {
        body(me);
        index += 1;
    }
}

// Legacy monitor adapters already require their input pointer to be a valid C string.
macro_rules! monitor_bytes {
    ($value:expr) => {
        event_c_bytes!($value)
    };
}

unsafe fn monitor_report(
    mut ms: *mut monitor_set,
    mut me: *mut MonitorItem,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    value: &BStr,
    last: Option<&BStr>,
) {
    let mut change: monitor_change = monitor_change {
        name: ptr::null(),
        value: ptr::null(),
        last: ptr::null(),
        client: ptr::null_mut(),
        model: (*ms).model,
        session: None,
        winlink: None,
        pane: None,
    };
    let name = build_c_string_or_fatal(|out| out.bytes(&(*me).name));
    let value = build_c_string_or_fatal(|out| out.bytes(value));
    let last = match last {
        Some(last) => Some(build_c_string_or_fatal(|out| out.bytes(last))),
        None => None,
    };
    log_debug(
        b"%s: %s changed to %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"monitor_report\0".as_ptr() as *const ::core::ffi::c_char,
        name.as_ptr(),
        value.as_ptr(),
    );
    (*me).fire_count += 1;
    (*me).fire_time = current_time;
    change.name = name.as_ptr();
    change.value = value.as_ptr();
    change.last = match &last {
        Some(last) => last.as_ptr(),
        None => ptr::null(),
    };
    change.client = (*ms).client;
    change.set_session(s.as_ref());
    change.set_winlink(wl.as_ref());
    change.set_pane(wp.as_ref());
    // A report can remove its own subscription; keep the callback alive until it returns.
    let callback = Rc::clone(&(*ms).cb);
    callback(&raw mut change);
}
/// Records one expansion against the value `last` holds and reports a change.
///
/// `last` names the slot this observation belongs to: the subscription's own
/// for a session, or the observed pane's or window's for the other kinds.
unsafe fn monitor_check_value(
    ms: *mut monitor_set,
    me: *mut MonitorItem,
    s: *mut session,
    wl: *mut winlink,
    wp: *mut window_pane,
    value: BString,
    last: *mut Option<BString>,
) {
    if (*last)
        .as_ref()
        .map(|last| last.as_slice())
        == Some(value.as_slice())
    {
        return;
    }

    // The value being replaced is what the report quotes as "last", so it is
    // held until the callback has read it and released when this returns.
    let previous = (*last).replace(value);
    let current = (*last)
        .as_ref()
        .expect("the expansion was just stored");

    // A first value is only reported when the subscription asked to hear one.
    if previous.is_none() && (*me).flags & MONITOR_NOTIFY_INITIAL == 0 {
        return;
    }
    if !(*me).flags & MONITOR_NOTIFY_TRUE != 0 || format_true_bytes(current) {
        monitor_report(
            ms,
            me,
            s,
            wl,
            wp,
            current
                .as_slice()
                .as_bstr(),
            previous
                .as_ref()
                .map(|last| {
                    last.as_slice()
                        .as_bstr()
                }),
        );
    }
}
unsafe fn monitor_check_session(mut ms: *mut monitor_set, mut me: *mut MonitorItem, mut ft: *mut format_tree) {
    let mut s: *mut session = monitor_get_session(ms);
    // SAFETY: the caller lends this tree exclusively for the current expansion.
    let tree = &mut *ft;
    let value = tree.expand(&(*me).format);
    monitor_check_value(ms, me, s, ptr::null_mut(), ptr::null_mut(), value, &raw mut (*me).last);
}
unsafe fn monitor_check_pane(mut ms: *mut monitor_set, mut me: *mut MonitorItem) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut w: *mut window = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut mp: *mut MonitorTarget = ptr::null_mut();
    wp = window_pane_find_by_id(PaneId::new((*me).id));
    if wp.is_null() || crate::mux::window::window_pane_fd(wp).is_none() {
        return;
    }
    let pane = &*wp;
    w = pane.window();
    wl = window_winlinks_first(w);
    while !wl.is_null() {
        let winlink = &*wl;
        if winlink.session() == s {
            ft = monitor_create_formats(c, s, wl, wp);
            // SAFETY: this newly created tree is exclusively owned until `format_free` below.
            let tree = &mut *ft;
            let value = tree.expand(&(*me).format);
            format_free(ft);
            mp = (*me)
                .panes
                .observe(MonitorTargetKey {
                    id: (*wp)
                        .id
                        .get(),
                    idx: (*wl).idx as u32,
                });
            monitor_check_value(ms, me, s, wl, wp, value, &raw mut (*mp).last);
        }
        wl = window_winlinks_next(w, wl);
    }
}
unsafe fn monitor_check_all_panes_one(
    mut ms: *mut monitor_set,
    mut me: *mut MonitorItem,
    mut ft: *mut format_tree,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
) {
    let mut s: *mut session = monitor_get_session(ms);
    // SAFETY: the caller lends this tree exclusively for the current expansion.
    let tree = &mut *ft;
    let value = tree.expand(&(*me).format);
    let mp = (*me)
        .panes
        .observe(MonitorTargetKey {
            id: (*wp)
                .id
                .get(),
            idx: (*wl).idx as u32,
        });
    (*mp).generation = (*ms).generation;
    monitor_check_value(ms, me, s, wl, wp, value, &raw mut (*mp).last);
}
unsafe fn monitor_check_window(mut ms: *mut monitor_set, mut me: *mut MonitorItem) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut w: *mut window = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut mw: *mut MonitorTarget = ptr::null_mut();
    w = window_find_by_id(WindowId::new((*me).id));
    if w.is_null() {
        return;
    }
    wl = window_winlinks_first(w);
    while !wl.is_null() {
        let winlink = &*wl;
        if winlink.session() == s {
            ft = monitor_create_formats(c, s, wl, ptr::null_mut());
            // SAFETY: this newly created tree is exclusively owned until `format_free` below.
            let tree = &mut *ft;
            let value = tree.expand(&(*me).format);
            format_free(ft);
            mw = (*me)
                .windows
                .observe(MonitorTargetKey {
                    id: (*w)
                        .id
                        .get(),
                    idx: (*wl).idx as u32,
                });
            monitor_check_value(ms, me, s, wl, ptr::null_mut(), value, &raw mut (*mw).last);
        }
        wl = window_winlinks_next(w, wl);
    }
}
unsafe fn monitor_check_all_windows_one(
    mut ms: *mut monitor_set,
    mut me: *mut MonitorItem,
    mut ft: *mut format_tree,
    mut wl: *mut winlink,
) {
    let mut s: *mut session = monitor_get_session(ms);
    let winlink = &*wl;
    let window = &*winlink.window();
    // SAFETY: the caller lends this tree exclusively for the current expansion.
    let tree = &mut *ft;
    let value = tree.expand(&(*me).format);
    let mw = (*me)
        .windows
        .observe(MonitorTargetKey {
            id: window
                .id
                .get(),
            idx: winlink.idx as u32,
        });
    (*mw).generation = (*ms).generation;
    monitor_check_value(ms, me, s, wl, ptr::null_mut(), value, &raw mut (*mw).last);
}
unsafe fn monitor_check_sessions(mut ms: *mut monitor_set) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut ft: *mut format_tree = ptr::null_mut();
    ft = monitor_create_formats(c, s, ptr::null_mut(), ptr::null_mut());
    monitor_for_each_item(ms, |me| unsafe {
        if (*me).r#type == monitor_type::MONITOR_SESSION {
            monitor_check_session(ms, me, ft);
        }
    });
    format_free(ft);
}
unsafe fn monitor_check_panes_windows(mut ms: *mut monitor_set) {
    monitor_for_each_item(ms, |me| unsafe {
        match (*me).r#type {
            monitor_type::MONITOR_PANE => {
                monitor_check_pane(ms, me);
            }
            monitor_type::MONITOR_WINDOW => {
                monitor_check_window(ms, me);
            }
            monitor_type::MONITOR_SESSION
            | monitor_type::MONITOR_ALL_PANES
            | monitor_type::MONITOR_ALL_WINDOWS
            | _ => {}
        }
    });
}
/// The scan every all-panes and all-windows subscription is stamped with next.
///
/// A long-lived all-panes/all-windows monitor can exhaust u32 scans; zero is
/// reserved for targets that no scan has reached yet.
unsafe fn monitor_next_generation(ms: *mut monitor_set) -> u32 {
    (*ms).generation = (*ms)
        .generation
        .wrapping_add(1);
    if (*ms).generation == 0 {
        (*ms).generation = 1;
    }
    (*ms).generation
}
unsafe fn monitor_check_all_panes(mut ms: *mut monitor_set) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut wp: *mut window_pane = ptr::null_mut();
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let generation = monitor_next_generation(ms);
    wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        let winlink = &*wl;
        let window = winlink.window();
        wp = crate::mux::window::window_pane_first(window);
        while !wp.is_null() {
            ft = monitor_create_formats(c, s, wl, wp);
            monitor_for_each_item(ms, |me| unsafe {
                if (*me).r#type == monitor_type::MONITOR_ALL_PANES {
                    monitor_check_all_panes_one(ms, me, ft, wl, wp);
                }
            });
            format_free(ft);
            wp = crate::mux::window::window_pane_next(window, wp);
        }
        wl = winlinks_next(wl);
    }
    monitor_for_each_item(ms, |me| unsafe {
        if (*me).r#type == monitor_type::MONITOR_ALL_PANES {
            (*me)
                .panes
                .sweep(generation);
        }
    });
}
unsafe fn monitor_check_all_windows(mut ms: *mut monitor_set) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut ft: *mut format_tree = ptr::null_mut();
    let mut wl: *mut winlink = ptr::null_mut();
    let generation = monitor_next_generation(ms);
    wl = winlinks_first(&raw mut (*s).windows);
    while !wl.is_null() {
        ft = monitor_create_formats(c, s, wl, ptr::null_mut());
        monitor_for_each_item(ms, |me| unsafe {
            if (*me).r#type == monitor_type::MONITOR_ALL_WINDOWS {
                monitor_check_all_windows_one(ms, me, ft, wl);
            }
        });
        format_free(ft);
        wl = winlinks_next(wl);
    }
    monitor_for_each_item(ms, |me| unsafe {
        if (*me).r#type == monitor_type::MONITOR_ALL_WINDOWS {
            (*me)
                .windows
                .sweep(generation);
        }
    });
}
unsafe fn monitor_arm(core: CoreHandle, key: MonitorKey, ms: *mut monitor_set) {
    let owner = DeadlineOwner::Monitor(key);
    if core.is_armed(owner, DeadlineKind::MonitorSubscriptions) {
        return;
    }
    core.try_arm(
        owner,
        DeadlineKind::MonitorSubscriptions,
        (*ms).deadline_order,
        Instant::now() + Duration::from_secs(1),
    )
    .unwrap_or_else(|_| {
        fatalx(
            b"out of memory\0"
                .as_ptr()
                .cast(),
        )
    });
}

unsafe fn monitor_timer(core: CoreHandle, key: MonitorKey, mut ms: *mut monitor_set) {
    let mut have_session = false;
    let mut have_all_panes = false;
    let mut have_all_windows = false;
    log_debug(
        b"%s: timer fired\0".as_ptr() as *const ::core::ffi::c_char,
        b"monitor_timer\0".as_ptr() as *const ::core::ffi::c_char,
    );
    monitor_arm(core, key, ms);
    if monitor_get_session(ms).is_null() {
        return;
    }
    monitor_for_each_item(ms, |me| unsafe {
        match (*me).r#type {
            monitor_type::MONITOR_SESSION => {
                have_session = true;
            }
            monitor_type::MONITOR_ALL_PANES => {
                have_all_panes = true;
            }
            monitor_type::MONITOR_ALL_WINDOWS => {
                have_all_windows = true;
            }
            monitor_type::MONITOR_PANE | monitor_type::MONITOR_WINDOW | _ => {}
        }
    });
    if have_session {
        monitor_check_sessions(ms);
    }
    monitor_check_panes_windows(ms);
    if have_all_panes {
        monitor_check_all_panes(ms);
    }
    if have_all_windows {
        monitor_check_all_windows(ms);
    }
}
unsafe fn monitor_create(
    core: CoreHandle,
    client: *mut client,
    session: *mut session,
    cb: impl Fn(*mut monitor_change) + 'static,
) -> MonitorKey {
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| {
            fatalx(
                b"monitor deadline order exhausted\0"
                    .as_ptr()
                    .cast(),
            )
        });
    let callback_size = size_of_val(&cb);
    let cb: Rc<dyn Fn(*mut monitor_change)> =
        Rc::try_new(cb).unwrap_or_else(|_| events_out_of_memory(callback_size));
    let owner = Box::try_new(monitor_set {
        model: core,
        client,
        session: session
            .as_ref()
            .and_then(|session| session.key),
        cb,
        items: MonitorItems::new(),
        deadline_order,
        generation: 0,
    })
    .unwrap_or_else(|_| events_out_of_memory(size_of::<monitor_set>()));
    core.with_registry(|registry| {
        registry
            .try_insert_monitor(owner)
            .unwrap_or_else(|_| {
                fatalx(
                    b"monitor registry full\0"
                        .as_ptr()
                        .cast(),
                )
            })
    })
}
pub(crate) unsafe fn monitor_create_client(
    c: *mut client,
    cb: impl Fn(*mut monitor_change) + 'static,
) -> MonitorKey {
    let core = (*c)
        .core_handle
        .expect("monitor client missing core handle");
    monitor_create(core, c, ptr::null_mut(), cb)
}
pub(crate) unsafe fn monitor_create_session(
    s: *mut session,
    core: CoreHandle,
    cb: impl Fn(*mut monitor_change) + 'static,
) -> MonitorKey {
    if !s.is_null() {
        session_add_ref(s, b"monitor_create_session\0".as_ptr() as *const ::core::ffi::c_char);
    }
    monitor_create(core, ptr::null_mut(), s, cb)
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
    let ms: *mut monitor_set = owner.as_mut();
    // The subscriptions go before the set that held them; dropping each
    // releases the targets it observed and the values it remembered.
    drop(
        (*ms)
            .items
            .take_all(),
    );
    let session = (*ms).session();
    if !session.is_null() {
        session_remove_ref(session, b"monitor_destroy\0".as_ptr() as *const ::core::ffi::c_char);
    }
    drop(owner);
}

pub(crate) unsafe fn monitor_handle_deadline(io: &mut IoContext<'_>, due: DueDeadline) {
    let DeadlineOwner::Monitor(key) = due.owner else {
        return;
    };
    if due.kind != DeadlineKind::MonitorSubscriptions {
        return;
    }
    let core = io.core_handle();
    if let Some(ms) = monitor_resolve(core, key) {
        monitor_timer(core, key, ms);
    }
}
pub unsafe fn monitor_parse(
    mut value: *const ::core::ffi::c_char,
    mut name: *mut *mut ::core::ffi::c_char,
    mut r#type: *mut monitor_type,
    mut id: *mut i32,
    mut format: *mut *mut ::core::ffi::c_char,
) -> i32 {
    let mut copy: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut what: *mut ::core::ffi::c_char = ptr::null_mut();
    let mut split: *mut ::core::ffi::c_char = ptr::null_mut();
    copy = xstrdup(value);
    *id = -1 as i32;
    what = strchr(copy, ':' as ::core::ffi::c_int);
    '_fail: {
        if !what.is_null() {
            let c2rust_fresh0 = what;
            what = what.offset(1);
            *c2rust_fresh0 = '\0' as ::core::ffi::c_char;
            split = strchr(what, ':' as ::core::ffi::c_int);
            if !split.is_null() {
                let c2rust_fresh1 = split;
                split = split.offset(1);
                *c2rust_fresh1 = '\0' as ::core::ffi::c_char;
                if strcmp(what, b"%*\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int {
                    *r#type = monitor_type::MONITOR_ALL_PANES;
                } else if sscanf(what, b"%%%d\0".as_ptr() as *const ::core::ffi::c_char, id)
                    == 1 as ::core::ffi::c_int
                    && *id >= 0 as i32
                {
                    *r#type = monitor_type::MONITOR_PANE;
                } else if strcmp(what, b"@*\0".as_ptr() as *const ::core::ffi::c_char) == 0 as ::core::ffi::c_int
                {
                    *r#type = monitor_type::MONITOR_ALL_WINDOWS;
                } else if sscanf(what, b"@%d\0".as_ptr() as *const ::core::ffi::c_char, id)
                    == 1 as ::core::ffi::c_int
                    && *id >= 0 as i32
                {
                    *r#type = monitor_type::MONITOR_WINDOW;
                } else if *what as i32 == '\0' as i32 {
                    *r#type = monitor_type::MONITOR_SESSION;
                } else {
                    break '_fail;
                }
                *name = xstrdup(copy);
                *format = xstrdup(split);
                free(copy as *mut ::core::ffi::c_void);
                return 0 as i32;
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
    return -1 as i32;
}
pub(crate) unsafe fn monitor_add(
    core: CoreHandle,
    key: MonitorKey,
    mut name: *const ::core::ffi::c_char,
    mut r#type: monitor_type,
    mut id: i32,
    mut format: *const ::core::ffi::c_char,
    mut flags: i32,
) {
    let Some(ms) = monitor_resolve(core, key) else {
        return;
    };
    let me = Box::try_new(MonitorItem {
        name: events_own_bytes(monitor_bytes!(name)),
        format: events_own_bytes(monitor_bytes!(format)),
        r#type,
        id: id as u32,
        flags,
        last: None,
        panes: MonitorTargets::new(),
        windows: MonitorTargets::new(),
        fire_count: 0,
        fire_time: 0,
    })
    .unwrap_or_else(|_| events_out_of_memory(size_of::<MonitorItem>()));
    (*ms)
        .items
        .replace(me);
    monitor_arm(core, key, ms);
}
pub(crate) unsafe fn monitor_remove(core: CoreHandle, key: MonitorKey, mut name: *const ::core::ffi::c_char) {
    let Some(ms) = monitor_resolve(core, key) else {
        return;
    };
    (*ms)
        .items
        .forget(monitor_bytes!(name));
    if (*ms)
        .items
        .is_empty()
    {
        core.disarm(DeadlineOwner::Monitor(key), DeadlineKind::MonitorSubscriptions);
    }
}
pub(crate) unsafe fn monitor_get_fire_count(
    core: CoreHandle,
    key: MonitorKey,
    mut name: *const ::core::ffi::c_char,
) -> u32 {
    match monitor_find_item(core, key, name) {
        Some(me) => (*me).fire_count,
        None => 0 as u32,
    }
}
pub(crate) unsafe fn monitor_get_fire_time(
    core: CoreHandle,
    key: MonitorKey,
    mut name: *const ::core::ffi::c_char,
) -> i64 {
    match monitor_find_item(core, key, name) {
        Some(me) => (*me).fire_time,
        None => 0 as i64,
    }
}

/// The subscription `name` names in the set `key` names, if both still exist.
unsafe fn monitor_find_item(
    core: CoreHandle,
    key: MonitorKey,
    name: *const ::core::ffi::c_char,
) -> Option<*mut MonitorItem> {
    let ms = monitor_resolve(core, key)?;
    (*ms)
        .items
        .find(monitor_bytes!(name))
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
        fn item(name: &CStr) -> Box<MonitorItem> {
            Box::new(MonitorItem {
                name: events_own_bytes(name.to_bytes()),
                format: b"#{pane_dead}"
                    .as_slice()
                    .into(),
                r#type: monitor_type::MONITOR_SESSION,
                id: 0,
                flags: 0,
                last: None,
                panes: MonitorTargets::new(),
                windows: MonitorTargets::new(),
                fire_count: 0,
                fire_time: 0,
            })
        }

        /// The names the positional walk visits, which is what every check in
        /// `monitor.rs` sees.
        fn walked_names(items: &mut MonitorItems) -> Vec<Vec<u8>> {
            let mut names = Vec::new();
            let mut index = 0;
            while let Some(me) = items.nth(index) {
                names.push(unsafe {
                    (*me)
                        .name
                        .as_bytes()
                        .to_vec()
                });
                index += 1;
            }
            names
        }

        fn key(id: u32, idx: u32) -> MonitorTargetKey {
            MonitorTargetKey {
                id,
                idx,
            }
        }

        #[derive(Debug, PartialEq, Eq)]
        struct Report {
            name: Vec<u8>,
            value: Vec<u8>,
            last: Option<Vec<u8>>,
        }

        unsafe fn record_report(change: *mut monitor_change, reports: *mut Vec<Report>) {
            let reports = &mut *reports;
            let change = &*change;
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
                let mut reports = Box::new(Vec::new());
                let key = unsafe {
                    monitor_create_session(ptr::null_mut(), core.handle(), {
                        let reports = &raw mut *reports;
                        move |change| record_report(change, reports)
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
            fn set(&self) -> *mut monitor_set {
                monitor_resolve(self.handle(), self.key).expect("the fixture's monitor is still registered")
            }

            fn add(&mut self, name: &CStr, flags: core::ffi::c_int) -> *mut MonitorItem {
                let _entered = self
                    .runtime
                    .enter();
                unsafe {
                    monitor_add(
                        self.handle(),
                        self.key,
                        name.as_ptr(),
                        monitor_type::MONITOR_SESSION,
                        -1,
                        c"#{session_name}".as_ptr(),
                        flags,
                    );
                    (*self.set())
                        .items
                        .find(name.to_bytes())
                        .expect("monitor_add registered the subscription")
                }
            }

            /// Releases the set early, the way a client's teardown does, so a case can
            /// go on to use the key it left behind.
            fn destroy(&mut self) {
                unsafe { monitor_destroy(self.handle(), self.key) };
                self.destroyed = true;
            }

            unsafe fn check(&mut self, item: *mut MonitorItem, value: &[u8]) {
                monitor_check_value(
                    self.set(),
                    item,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    BString::from(value),
                    &raw mut (*item).last,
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
            let mut items = MonitorItems::new();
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
            let mut items = MonitorItems::new();
            items.replace(item(c"@one"));
            let me = items
                .find(b"@one")
                .expect("the subscription was just added");
            unsafe { (*me).fire_count = 7 };

            items.replace(item(c"@one"));

            assert_eq!(
                walked_names(&mut items),
                [b"@one".to_vec()],
                "a replaced name must not leave a second subscription behind",
            );
            let me = items
                .find(b"@one")
                .expect("the replacement is registered");
            assert_eq!(unsafe { (*me).fire_count }, 0, "the replacement starts its own firing history",);
        }

        #[test]
        fn forgetting_a_name_leaves_the_others() {
            let mut items = MonitorItems::new();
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
            let mut items = MonitorItems::new();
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
            let mut targets = MonitorTargets::new();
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
            let mut targets = MonitorTargets::new();
            let first = targets.observe(key(1, 0));
            unsafe {
                (*first).last = Some(
                    b"on"
                        .as_slice()
                        .into(),
                )
            };

            let again = targets.observe(key(1, 0));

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
            let mut targets = MonitorTargets::new();
            unsafe {
                for observed in [key(1, 0), key(2, 0), key(3, 0)] {
                    let _ = targets.observe(observed);
                }
                (*targets.observe(key(1, 0))).generation = 4;
                (*targets.observe(key(3, 0))).generation = 4;
            }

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
            assert_eq!(unsafe { monitor_get_fire_count(fixture.handle(), fixture.key, c"quiet".as_ptr()) }, 1,);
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
        fn monitor_add_replacement_and_remove_reset_then_drop_subscription_state() {
            let mut fixture = MonitorFixture::new();
            let original = fixture.add(c"replace", MONITOR_NOTIFY_INITIAL);
            unsafe {
                fixture.check(original, b"old");
                let target = (*original)
                    .panes
                    .observe(key(9, 2));
                (*target).last = Some(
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

            unsafe { monitor_remove(fixture.handle(), fixture.key, c"replace".as_ptr()) };
            assert!(unsafe {
                (*fixture.set())
                    .items
                    .is_empty()
            });
            assert_eq!(
                unsafe { monitor_get_fire_count(fixture.handle(), fixture.key, c"replace".as_ptr()) },
                0,
                "a removed subscription is no longer queryable",
            );
        }

        #[test]
        fn target_sweep_forgets_values_across_the_nonzero_generation_boundary() {
            let mut fixture = MonitorFixture::new();
            let item = fixture.add(c"targets", MONITOR_NOTIFY_INITIAL);
            unsafe {
                (*item).r#type = monitor_type::MONITOR_ALL_PANES;
                (*fixture.set()).generation = u32::MAX;
                let generation = monitor_next_generation(fixture.set());
                assert_eq!(generation, 1, "zero is reserved for an unseen target");

                let current = (*item)
                    .panes
                    .observe(key(1, 0));
                (*current).generation = generation;
                monitor_check_value(
                    fixture.set(),
                    item,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    BString::from(b"remembered".as_slice()),
                    &raw mut (*current).last,
                );
                let stale = (*item)
                    .panes
                    .observe(key(2, 0));
                (*stale).generation = u32::MAX;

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

                let next = monitor_next_generation(fixture.set());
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
                    (*observed_again)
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

            unsafe { monitor_remove(fixture.handle(), fixture.key, c"armed".as_ptr()) };
            assert!(!subscriptions_armed(&fixture), "the last subscription leaving is what disarms the timer",);
        }

        #[test]
        fn destroying_a_set_releases_its_registry_entry_and_its_deadline() {
            let mut fixture = MonitorFixture::new();
            fixture.add(c"doomed", 0);
            assert!(subscriptions_armed(&fixture));

            fixture.destroy();

            assert!(
                monitor_resolve(fixture.handle(), fixture.key).is_none(),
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
                    c"stale".as_ptr(),
                    monitor_type::MONITOR_SESSION,
                    -1,
                    c"#{session_name}".as_ptr(),
                    0,
                );
                monitor_remove(fixture.handle(), fixture.key, c"stale".as_ptr());
                monitor_destroy(fixture.handle(), fixture.key);

                assert_eq!(monitor_get_fire_count(fixture.handle(), fixture.key, c"stale".as_ptr()), 0,);
                assert_eq!(monitor_get_fire_time(fixture.handle(), fixture.key, c"stale".as_ptr()), 0,);
            }
            assert!(
                monitor_resolve(fixture.handle(), fixture.key).is_none(),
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
                        Self::ItemRoom => first_reservation_size::<Box<MonitorItem>>(),
                        Self::TargetRoom => first_reservation_size::<Box<MonitorTarget>>(),
                    }
                }

                fn diagnostic_size(self) -> usize {
                    match self {
                        Self::ItemRoom => size_of::<Box<MonitorItem>>(),
                        Self::TargetRoom => size_of::<Box<MonitorTarget>>(),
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

            fn idle_monitor_cb(_change: *mut monitor_change) {}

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
                    log_open(c"events-monitor-allocation".as_ptr());
                    let key =
                        monitor_create_session(ptr::null_mut(), core.handle(), |change| idle_monitor_cb(change));
                    arm_interposer();
                    monitor_add(
                        core.handle(),
                        key,
                        c"item".as_ptr(),
                        monitor_type::MONITOR_SESSION,
                        -1,
                        c"value".as_ptr(),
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
                unsafe {
                    log_add_level();
                    log_open(c"events-monitor-allocation".as_ptr());
                }
                let mut targets = MonitorTargets::new();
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
