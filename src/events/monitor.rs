use crate::app::server_client::client;
use crate::app::{core::CoreHandle, driver::IoContext};
pub use crate::command::cmd_queue::cmdq_item;
pub use crate::format::format_tree;
use crate::format::{
    format_create_no_jobs, format_defaults, format_expand, format_free, format_true,
};
use crate::mux::model::MonitorKey;
pub use crate::mux::session::session;
use crate::mux::session::{session_find_by_id, sessions, sessions_RB_MINMAX};
pub use crate::mux::window::{window, window_pane, winlink, winlinks};
use crate::mux::window::{window_find_by_id, window_pane_find_by_id};
use crate::mux::{PaneId, WindowId};
use crate::runtime::deadline::{DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DueDeadline};

unsafe extern "C" {
    unsafe fn xstrdup(_: *const ::core::ffi::c_char) -> *mut ::core::ffi::c_char;
    static mut current_time: time_t;
    unsafe fn winlinks_RB_NEXT(_: *mut winlink) -> *mut winlink;
    unsafe fn winlinks_RB_MINMAX(_: *mut winlinks, _: ::core::ffi::c_int) -> *mut winlink;
    unsafe fn session_add_ref(_: *mut session, _: *const ::core::ffi::c_char);
    unsafe fn session_remove_ref(_: *mut session, _: *const ::core::ffi::c_char);
    unsafe fn log_debug(_: *const ::core::ffi::c_char, ...);
    unsafe fn fatalx(_: *const ::core::ffi::c_char, ...) -> !;
}
use crate::platform::libc_bindings::{free, sscanf, strchr, strcmp};
pub use crate::platform::libc_bindings::{time_t, u_int};
use std::ffi::{CStr, CString};
use std::time::Duration;
use tokio::time::Instant;

// This domain's allocation-failure policy, kept where the rest of the events
// domain keeps it so a refused monitor allocation ends the way a refused sink
// allocation does.
use super::{events_out_of_memory, events_own_c_string};

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct monitor_type(pub ::core::ffi::c_uint);
impl monitor_type {
    pub const MONITOR_SESSION: Self = Self(0);
    pub const MONITOR_PANE: Self = Self(1);
    pub const MONITOR_ALL_PANES: Self = Self(2);
    pub const MONITOR_WINDOW: Self = Self(3);
    pub const MONITOR_ALL_WINDOWS: Self = Self(4);
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct monitor_change {
    pub name: *const ::core::ffi::c_char,
    pub value: *const ::core::ffi::c_char,
    pub last: *const ::core::ffi::c_char,
    pub c: *mut client,
    pub s: *mut session,
    pub wl: *mut winlink,
    pub wp: *mut window_pane,
}
pub type monitor_cb = Option<unsafe fn(*mut monitor_change, *mut ::core::ffi::c_void) -> ()>;
/// One client's or session's subscriptions, and the timer that checks them.
///
/// Outside this file a set is named by its [`MonitorKey`]; what it owns and
/// where it lives are this file's business. [`ModelRegistry`] holds the `Box`,
/// and [`monitor_destroy`] is the only way to get it back.
///
/// [`ModelRegistry`]: crate::mux::model::ModelRegistry
pub struct monitor_set {
    pub client: *mut client,
    pub session: *mut session,
    pub cb: monitor_cb,
    pub data: *mut ::core::ffi::c_void,
    items: MonitorItems,
    pub(crate) deadline_order: DeadlineDispatchOrder,
    pub generation: u_int,
}

/// The set `key` names, or `None` once it has been destroyed.
///
/// The pointer deliberately leaves the registry borrow: a check expands
/// formats and runs the subscriber's callback, and both reach back into the
/// registry, so nothing may still be holding it borrowed when they run.
///
/// A key that no longer resolves is not an error. Owners destroy their set
/// while their own teardown is still unwinding, so every operation here is a
/// no-op once the set is gone.
unsafe fn monitor_resolve(core: CoreHandle, key: MonitorKey) -> Option<*mut monitor_set> {
    core.with_registry(|registry| registry.monitor_mut(key).map(|ms| &raw mut *ms))
}

/// One subscription: what to expand, where to expand it, and what it last
/// reported.
struct MonitorItem {
    name: CString,
    format: CString,
    r#type: monitor_type,
    id: u_int,
    flags: ::core::ffi::c_int,
    /// Value a session subscription last reported. The pane and window kinds
    /// keep one of these per target instead, because they expand the format
    /// once for each.
    last: Option<CString>,
    panes: MonitorTargets,
    windows: MonitorTargets,
    fire_count: u_int,
    fire_time: time_t,
}

/// Which pane or window, in which winlink, a value was observed for.
///
/// Upstream kept two trees keyed on `(pane, idx)` and `(window, idx)`. They
/// differed only in the name of the id, so both orders are this one.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct MonitorTargetKey {
    id: u_int,
    idx: u_int,
}

/// One target a subscription is observing.
struct MonitorTarget {
    key: MonitorTargetKey,
    /// Value last reported for this target, absent until the first scan.
    last: Option<CString>,
    /// Scan that last refreshed this target; see [`MonitorTargets::sweep`].
    generation: u_int,
}

pub const RB_NEGINF: ::core::ffi::c_int = -1 as ::core::ffi::c_int;
pub const MONITOR_NOTIFY_INITIAL: ::core::ffi::c_int = 0x1 as ::core::ffi::c_int;
pub const MONITOR_NOTIFY_TRUE: ::core::ffi::c_int = 0x2 as ::core::ffi::c_int;
pub const FORMAT_NOJOBS: ::core::ffi::c_int = 0x4 as ::core::ffi::c_int;
unsafe fn monitor_get_session(mut ms: *mut monitor_set) -> *mut session {
    let mut s: *mut session = ::core::ptr::null_mut::<session>();
    if !(*ms).client.is_null() {
        return (*(*ms).client).session;
    }
    s = (*ms).session;
    if s.is_null() {
        return sessions_RB_MINMAX(&raw mut sessions, RB_NEGINF);
    }
    if session_find_by_id((*s).id) != s {
        return ::core::ptr::null_mut::<session>();
    }
    return s;
}
unsafe fn monitor_create_formats(
    mut c: *mut client,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
) -> *mut format_tree {
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    ft = format_create_no_jobs(
        ::core::ptr::null_mut::<client>(),
        ::core::ptr::null_mut::<cmdq_item>(),
        0 as ::core::ffi::c_int,
        FORMAT_NOJOBS,
    );
    format_defaults(ft, c, s, wl, wp);
    return ft;
}
/// The targets one subscription is observing, in `(id, idx)` order.
///
/// That order is the one upstream's RB tree gave the sweep and teardown walks,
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
    unsafe fn observe(&mut self, key: MonitorTargetKey) -> *mut MonitorTarget {
        let slot = match self.entries.binary_search_by_key(&key, |target| target.key) {
            Ok(slot) => slot,
            Err(slot) => {
                if self.entries.try_reserve(1).is_err() {
                    events_out_of_memory(::core::mem::size_of::<Box<MonitorTarget>>());
                }
                let target = Box::try_new(MonitorTarget {
                    key,
                    last: None,
                    generation: 0,
                })
                .unwrap_or_else(|_| events_out_of_memory(::core::mem::size_of::<MonitorTarget>()));
                self.entries.insert(slot, target);
                slot
            }
        };
        &raw mut *self.entries[slot]
    }

    /// Drops every target the scan `generation` did not refresh, which is how
    /// the all-panes and all-windows kinds forget what has gone away.
    fn sweep(&mut self, generation: u_int) {
        self.entries
            .retain(|target| target.generation == generation);
    }
}

/// The subscriptions one monitor set owns, in name order.
///
/// Upstream keyed the RB tree on `strcmp` of the name, so the order is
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

    fn slot(&self, name: &CStr) -> Result<usize, usize> {
        self.entries
            .binary_search_by(|item| item.name.as_bytes().cmp(name.to_bytes()))
    }

    fn find(&mut self, name: &CStr) -> Option<*mut MonitorItem> {
        let slot = self.slot(name).ok()?;
        Some(&raw mut *self.entries[slot])
    }

    /// The subscription in `index` position, in name order.
    ///
    /// Walking by position rather than by borrow leaves the registry free
    /// while a check runs, which is what upstream bought with the successor
    /// `RB_FOREACH_SAFE` precomputed.
    fn nth(&mut self, index: usize) -> Option<*mut MonitorItem> {
        self.entries.get_mut(index).map(|item| &raw mut **item)
    }

    /// Takes ownership of `item`. A name that is already subscribed loses its
    /// old subscription, which is released here along with everything it
    /// observed.
    unsafe fn replace(&mut self, item: Box<MonitorItem>) {
        match self.slot(&item.name) {
            Ok(slot) => self.entries[slot] = item,
            Err(slot) => {
                if self.entries.try_reserve(1).is_err() {
                    events_out_of_memory(::core::mem::size_of::<Box<MonitorItem>>());
                }
                self.entries.insert(slot, item);
            }
        }
    }

    /// Releases the subscription held under `name`, if there is one.
    fn forget(&mut self, name: &CStr) {
        if let Ok(slot) = self.slot(name) {
            drop(self.entries.remove(slot));
        }
    }

    fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Hands every subscription to the caller and leaves the registry empty,
    /// so teardown can release them before the set around them goes.
    fn take_all(&mut self) -> Vec<Box<MonitorItem>> {
        ::core::mem::take(&mut self.entries)
    }
}

/// Runs `body` on every subscription of `ms`, in name order.
unsafe fn monitor_for_each_item(ms: *mut monitor_set, mut body: impl FnMut(*mut MonitorItem)) {
    let mut index = 0;
    while let Some(me) = (*ms).items.nth(index) {
        body(me);
        index += 1;
    }
}

/// Takes over one format expansion.
///
/// `format_expand` still answers with a C allocation, so the copy out of it and
/// the release of it both happen here, at the one boundary that produces one,
/// rather than leaving a C-owned pointer inside a native subscription.
unsafe fn monitor_adopt_value(value: *mut ::core::ffi::c_char) -> CString {
    let owned = events_own_c_string(CStr::from_ptr(value));
    free(value as *mut ::core::ffi::c_void);
    owned
}

unsafe fn monitor_report(
    mut ms: *mut monitor_set,
    mut me: *mut MonitorItem,
    mut s: *mut session,
    mut wl: *mut winlink,
    mut wp: *mut window_pane,
    mut value: *const ::core::ffi::c_char,
    mut last: *const ::core::ffi::c_char,
) {
    let mut change: monitor_change = monitor_change {
        name: ::core::ptr::null::<::core::ffi::c_char>(),
        value: ::core::ptr::null::<::core::ffi::c_char>(),
        last: ::core::ptr::null::<::core::ffi::c_char>(),
        c: ::core::ptr::null_mut::<client>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
    };
    log_debug(
        b"%s: %s changed to %s\0".as_ptr() as *const ::core::ffi::c_char,
        b"monitor_report\0".as_ptr() as *const ::core::ffi::c_char,
        (*me).name.as_ptr(),
        value,
    );
    (*me).fire_count = (*me).fire_count.wrapping_add(1);
    (*me).fire_time = current_time;
    change.name = (*me).name.as_ptr();
    change.value = value;
    change.last = last;
    change.c = (*ms).client;
    change.s = s;
    change.wl = wl;
    change.wp = wp;
    (*ms).cb.expect("non-null function pointer")(&raw mut change, (*ms).data);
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
    value: *mut ::core::ffi::c_char,
    last: *mut Option<CString>,
) {
    let value = monitor_adopt_value(value);
    if (*last).as_deref() == Some(value.as_c_str()) {
        return;
    }

    // The value being replaced is what the report quotes as "last", so it is
    // held until the callback has read it and released when this returns.
    let previous = (*last).replace(value);
    let current = (*last).as_ref().expect("the expansion was just stored");

    // A first value is only reported when the subscription asked to hear one.
    if previous.is_none() && (*me).flags & MONITOR_NOTIFY_INITIAL == 0 {
        return;
    }
    if !(*me).flags & MONITOR_NOTIFY_TRUE != 0 || format_true(current.as_ptr()) != 0 {
        monitor_report(
            ms,
            me,
            s,
            wl,
            wp,
            current.as_ptr(),
            previous
                .as_ref()
                .map_or(::core::ptr::null(), |last| last.as_ptr()),
        );
    }
}
unsafe fn monitor_check_session(
    mut ms: *mut monitor_set,
    mut me: *mut MonitorItem,
    mut ft: *mut format_tree,
) {
    let mut s: *mut session = monitor_get_session(ms);
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    value = format_expand(ft, (*me).format.as_ptr());
    monitor_check_value(
        ms,
        me,
        s,
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
        value,
        &raw mut (*me).last,
    );
}
unsafe fn monitor_check_pane(mut ms: *mut monitor_set, mut me: *mut MonitorItem) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut mp: *mut MonitorTarget = ::core::ptr::null_mut::<MonitorTarget>();
    wp = window_pane_find_by_id(PaneId::new((*me).id));
    if wp.is_null() || (*wp).fd == -1 as ::core::ffi::c_int {
        return;
    }
    w = (*wp).window as *mut window;
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        if (*wl).session == s {
            ft = monitor_create_formats(c, s, wl, wp);
            value = format_expand(ft, (*me).format.as_ptr());
            format_free(ft);
            mp = (*me).panes.observe(MonitorTargetKey {
                id: (*wp).id.get(),
                idx: (*wl).idx as u_int,
            });
            monitor_check_value(ms, me, s, wl, wp, value, &raw mut (*mp).last);
        }
        wl = (*wl).wentry.tqe_next;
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
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut mp: *mut MonitorTarget = ::core::ptr::null_mut::<MonitorTarget>();
    value = format_expand(ft, (*me).format.as_ptr());
    mp = (*me).panes.observe(MonitorTargetKey {
        id: (*wp).id.get(),
        idx: (*wl).idx as u_int,
    });
    (*mp).generation = (*ms).generation;
    monitor_check_value(ms, me, s, wl, wp, value, &raw mut (*mp).last);
}
unsafe fn monitor_check_window(mut ms: *mut monitor_set, mut me: *mut MonitorItem) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut w: *mut window = ::core::ptr::null_mut::<window>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut mw: *mut MonitorTarget = ::core::ptr::null_mut::<MonitorTarget>();
    w = window_find_by_id(WindowId::new((*me).id));
    if w.is_null() {
        return;
    }
    wl = (*w).winlinks.tqh_first as *mut winlink;
    while !wl.is_null() {
        if (*wl).session == s {
            ft = monitor_create_formats(c, s, wl, ::core::ptr::null_mut::<window_pane>());
            value = format_expand(ft, (*me).format.as_ptr());
            format_free(ft);
            mw = (*me).windows.observe(MonitorTargetKey {
                id: (*w).id.get(),
                idx: (*wl).idx as u_int,
            });
            monitor_check_value(
                ms,
                me,
                s,
                wl,
                ::core::ptr::null_mut::<window_pane>(),
                value,
                &raw mut (*mw).last,
            );
        }
        wl = (*wl).wentry.tqe_next;
    }
}
unsafe fn monitor_check_all_windows_one(
    mut ms: *mut monitor_set,
    mut me: *mut MonitorItem,
    mut ft: *mut format_tree,
    mut wl: *mut winlink,
) {
    let mut s: *mut session = monitor_get_session(ms);
    let mut w: *mut window = (*wl).window;
    let mut value: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut mw: *mut MonitorTarget = ::core::ptr::null_mut::<MonitorTarget>();
    value = format_expand(ft, (*me).format.as_ptr());
    mw = (*me).windows.observe(MonitorTargetKey {
        id: (*w).id.get(),
        idx: (*wl).idx as u_int,
    });
    (*mw).generation = (*ms).generation;
    monitor_check_value(
        ms,
        me,
        s,
        wl,
        ::core::ptr::null_mut::<window_pane>(),
        value,
        &raw mut (*mw).last,
    );
}
unsafe fn monitor_check_sessions(mut ms: *mut monitor_set) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    ft = monitor_create_formats(
        c,
        s,
        ::core::ptr::null_mut::<winlink>(),
        ::core::ptr::null_mut::<window_pane>(),
    );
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
/// Wrapping past zero skips it, because zero is what a target that no scan has
/// reached yet carries.
unsafe fn monitor_next_generation(ms: *mut monitor_set) -> u_int {
    (*ms).generation = (*ms).generation.wrapping_add(1);
    if (*ms).generation == 0 as u_int {
        (*ms).generation = 1 as u_int;
    }
    (*ms).generation
}
unsafe fn monitor_check_all_panes(mut ms: *mut monitor_set) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut wp: *mut window_pane = ::core::ptr::null_mut::<window_pane>();
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let generation = monitor_next_generation(ms);
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        wp = (*(*wl).window).panes.tqh_first;
        while !wp.is_null() {
            ft = monitor_create_formats(c, s, wl, wp);
            monitor_for_each_item(ms, |me| unsafe {
                if (*me).r#type == monitor_type::MONITOR_ALL_PANES {
                    monitor_check_all_panes_one(ms, me, ft, wl, wp);
                }
            });
            format_free(ft);
            wp = (*wp).entry.tqe_next;
        }
        wl = winlinks_RB_NEXT(wl);
    }
    monitor_for_each_item(ms, |me| unsafe {
        if (*me).r#type == monitor_type::MONITOR_ALL_PANES {
            (*me).panes.sweep(generation);
        }
    });
}
unsafe fn monitor_check_all_windows(mut ms: *mut monitor_set) {
    let mut c: *mut client = (*ms).client;
    let mut s: *mut session = monitor_get_session(ms);
    let mut ft: *mut format_tree = ::core::ptr::null_mut::<format_tree>();
    let mut wl: *mut winlink = ::core::ptr::null_mut::<winlink>();
    let generation = monitor_next_generation(ms);
    wl = winlinks_RB_MINMAX(&raw mut (*s).windows, RB_NEGINF);
    while !wl.is_null() {
        ft = monitor_create_formats(c, s, wl, ::core::ptr::null_mut::<window_pane>());
        monitor_for_each_item(ms, |me| unsafe {
            if (*me).r#type == monitor_type::MONITOR_ALL_WINDOWS {
                monitor_check_all_windows_one(ms, me, ft, wl);
            }
        });
        format_free(ft);
        wl = winlinks_RB_NEXT(wl);
    }
    monitor_for_each_item(ms, |me| unsafe {
        if (*me).r#type == monitor_type::MONITOR_ALL_WINDOWS {
            (*me).windows.sweep(generation);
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
    .unwrap_or_else(|_| fatalx(b"out of memory\0".as_ptr().cast()));
}

unsafe fn monitor_timer(core: CoreHandle, key: MonitorKey, mut ms: *mut monitor_set) {
    let mut have_session: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut have_all_panes: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
    let mut have_all_windows: ::core::ffi::c_int = 0 as ::core::ffi::c_int;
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
                have_session = 1 as ::core::ffi::c_int;
            }
            monitor_type::MONITOR_ALL_PANES => {
                have_all_panes = 1 as ::core::ffi::c_int;
            }
            monitor_type::MONITOR_ALL_WINDOWS => {
                have_all_windows = 1 as ::core::ffi::c_int;
            }
            monitor_type::MONITOR_PANE | monitor_type::MONITOR_WINDOW | _ => {}
        }
    });
    if have_session != 0 {
        monitor_check_sessions(ms);
    }
    monitor_check_panes_windows(ms);
    if have_all_panes != 0 {
        monitor_check_all_panes(ms);
    }
    if have_all_windows != 0 {
        monitor_check_all_windows(ms);
    }
}
unsafe fn monitor_create(
    core: CoreHandle,
    client: *mut client,
    session: *mut session,
    mut cb: monitor_cb,
    mut data: *mut ::core::ffi::c_void,
) -> MonitorKey {
    let deadline_order = core
        .allocate_deadline_order()
        .unwrap_or_else(|_| fatalx(b"monitor deadline order exhausted\0".as_ptr().cast()));
    let owner = Box::try_new(monitor_set {
        client,
        session,
        cb,
        data,
        items: MonitorItems::new(),
        deadline_order,
        generation: 0,
    })
    .unwrap_or_else(|_| events_out_of_memory(::core::mem::size_of::<monitor_set>()));
    core.with_registry(|registry| {
        registry
            .try_insert_monitor(owner)
            .unwrap_or_else(|_| fatalx(b"monitor registry full\0".as_ptr().cast()))
    })
}
pub(crate) unsafe fn monitor_create_client(
    mut c: *mut client,
    mut cb: monitor_cb,
    mut data: *mut ::core::ffi::c_void,
) -> MonitorKey {
    let core = (*c)
        .core_handle
        .expect("monitor client missing core handle");
    monitor_create(core, c, ::core::ptr::null_mut(), cb, data)
}
pub(crate) unsafe fn monitor_create_session(
    mut s: *mut session,
    core: CoreHandle,
    mut cb: monitor_cb,
    mut data: *mut ::core::ffi::c_void,
) -> MonitorKey {
    if !s.is_null() {
        session_add_ref(
            s,
            b"monitor_create_session\0".as_ptr() as *const ::core::ffi::c_char,
        );
    }
    monitor_create(core, ::core::ptr::null_mut(), s, cb, data)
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
    drop((*ms).items.take_all());
    if !(*ms).session.is_null() {
        session_remove_ref(
            (*ms).session,
            b"monitor_destroy\0".as_ptr() as *const ::core::ffi::c_char,
        );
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
#[unsafe(no_mangle)]
pub unsafe extern "C" fn monitor_parse(
    mut value: *const ::core::ffi::c_char,
    mut name: *mut *mut ::core::ffi::c_char,
    mut r#type: *mut monitor_type,
    mut id: *mut ::core::ffi::c_int,
    mut format: *mut *mut ::core::ffi::c_char,
) -> ::core::ffi::c_int {
    let mut copy: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut what: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    let mut split: *mut ::core::ffi::c_char = ::core::ptr::null_mut::<::core::ffi::c_char>();
    copy = xstrdup(value);
    *id = -1 as ::core::ffi::c_int;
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
                if strcmp(what, b"%*\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    *r#type = monitor_type::MONITOR_ALL_PANES;
                } else if sscanf(what, b"%%%d\0".as_ptr() as *const ::core::ffi::c_char, id)
                    == 1 as ::core::ffi::c_int
                    && *id >= 0 as ::core::ffi::c_int
                {
                    *r#type = monitor_type::MONITOR_PANE;
                } else if strcmp(what, b"@*\0".as_ptr() as *const ::core::ffi::c_char)
                    == 0 as ::core::ffi::c_int
                {
                    *r#type = monitor_type::MONITOR_ALL_WINDOWS;
                } else if sscanf(what, b"@%d\0".as_ptr() as *const ::core::ffi::c_char, id)
                    == 1 as ::core::ffi::c_int
                    && *id >= 0 as ::core::ffi::c_int
                {
                    *r#type = monitor_type::MONITOR_WINDOW;
                } else if *what as ::core::ffi::c_int == '\0' as ::core::ffi::c_int {
                    *r#type = monitor_type::MONITOR_SESSION;
                } else {
                    break '_fail;
                }
                *name = xstrdup(copy);
                *format = xstrdup(split);
                free(copy as *mut ::core::ffi::c_void);
                return 0 as ::core::ffi::c_int;
            }
        }
    }
    free(copy as *mut ::core::ffi::c_void);
    return -1 as ::core::ffi::c_int;
}
pub(crate) unsafe fn monitor_add(
    core: CoreHandle,
    key: MonitorKey,
    mut name: *const ::core::ffi::c_char,
    mut r#type: monitor_type,
    mut id: ::core::ffi::c_int,
    mut format: *const ::core::ffi::c_char,
    mut flags: ::core::ffi::c_int,
) {
    let Some(ms) = monitor_resolve(core, key) else {
        return;
    };
    let me = Box::try_new(MonitorItem {
        name: events_own_c_string(CStr::from_ptr(name)),
        format: events_own_c_string(CStr::from_ptr(format)),
        r#type,
        id: id as u_int,
        flags,
        last: None,
        panes: MonitorTargets::new(),
        windows: MonitorTargets::new(),
        fire_count: 0,
        fire_time: 0,
    })
    .unwrap_or_else(|_| events_out_of_memory(::core::mem::size_of::<MonitorItem>()));
    (*ms).items.replace(me);
    monitor_arm(core, key, ms);
}
pub(crate) unsafe fn monitor_remove(
    core: CoreHandle,
    key: MonitorKey,
    mut name: *const ::core::ffi::c_char,
) {
    let Some(ms) = monitor_resolve(core, key) else {
        return;
    };
    (*ms).items.forget(CStr::from_ptr(name));
    if (*ms).items.is_empty() {
        core.disarm(
            DeadlineOwner::Monitor(key),
            DeadlineKind::MonitorSubscriptions,
        );
    }
}
pub(crate) unsafe fn monitor_get_fire_count(
    core: CoreHandle,
    key: MonitorKey,
    mut name: *const ::core::ffi::c_char,
) -> u_int {
    match monitor_find_item(core, key, name) {
        Some(me) => (*me).fire_count,
        None => 0 as u_int,
    }
}
pub(crate) unsafe fn monitor_get_fire_time(
    core: CoreHandle,
    key: MonitorKey,
    mut name: *const ::core::ffi::c_char,
) -> time_t {
    match monitor_find_item(core, key, name) {
        Some(me) => (*me).fire_time,
        None => 0 as time_t,
    }
}

/// The subscription `name` names in the set `key` names, if both still exist.
unsafe fn monitor_find_item(
    core: CoreHandle,
    key: MonitorKey,
    name: *const ::core::ffi::c_char,
) -> Option<*mut MonitorItem> {
    let ms = monitor_resolve(core, key)?;
    (*ms).items.find(CStr::from_ptr(name))
}
#[cfg(test)]
#[path = "monitor_registry_tests.rs"]
mod monitor_registry_tests;
