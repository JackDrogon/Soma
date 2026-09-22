//! Who is listening for an event, and what one fire of it is allowed to see.
//!
//! tmux kept the sinks in an intrusive `TAILQ` of `xcalloc`ed nodes and walked
//! that list while a sink was running, which is why a sink removed mid-fire was
//! only flagged and freed later. The sinks now live in [`EventRegistry`], the
//! one place this domain keeps them, but the timing rules are unchanged because
//! they are what a sink is allowed to rely on:
//!
//! - a fire calls sinks in the order they were registered;
//! - a sink added during a fire is not called by that fire, which is what the
//!   generation stamp decides;
//! - a sink removed during a fire is skipped from then on but stays readable,
//!   and is dropped once the outermost fire returns.
//!
//! The registry owns each sink in a `Box`, so the `*mut events_sink` a caller
//! holds stays valid however the registry's own storage moves.

pub mod hooks;
pub mod monitor;
pub mod payload;

use crate::app::log::fatal;
use crate::app::server_client::client;
pub use crate::command::cmd_find::cmd_find_state;
pub use crate::mux::session::session;
pub use crate::mux::window::{window, window_pane, winlink};
use crate::platform::libc_bindings::{__errno_location, ENOMEM};
use core::ffi::{c_char, c_void};
use std::collections::TryReserveError;
use std::ffi::{CStr, CString};

use crate::command::cmd_find::{
    cmd_find_from_client, cmd_find_from_pane, cmd_find_from_session, cmd_find_from_window,
    cmd_find_from_winlink,
};
pub use crate::events::payload::event_payload;
use crate::events::payload::{
    event_payload_create, event_payload_free, event_payload_log, event_payload_set_client,
    event_payload_set_int, event_payload_set_pane, event_payload_set_session,
    event_payload_set_string, event_payload_set_target, event_payload_set_window,
};
use crate::mux::session::session_alive;

unsafe extern "C" {
    unsafe fn log_get_level() -> ::core::ffi::c_int;
}
pub use crate::platform::libc_bindings::u_int;

/// Refusing one of this domain's own allocations keeps `xcalloc`'s contract:
/// the errno, the byte count and the exit status C reported.
unsafe fn events_out_of_memory(bytes: usize) -> ! {
    *__errno_location() = ENOMEM;
    fatal(c"xcalloc: allocating %zu bytes".as_ptr(), bytes)
}

/// An owned copy of a borrowed C string, under `xstrdup`'s failure policy:
/// there is no half-copied name worth keeping, so a refused allocation is fatal
/// under the diagnostic C reported.
fn events_own_c_string(value: &CStr) -> CString {
    fn try_own(value: &CStr) -> Result<CString, TryReserveError> {
        let bytes = value.to_bytes_with_nul();
        let mut owned = Vec::new();
        owned.try_reserve_exact(bytes.len())?;
        owned.extend_from_slice(bytes);
        Ok(CString::from_vec_with_nul(owned).expect("the copy kept its single trailing NUL"))
    }

    try_own(value).unwrap_or_else(|_| unsafe { fatal(c"xstrdup".as_ptr()) })
}

/// One registered sink: the event it waits for, what to call, and the data to
/// call it with.
///
/// A caller reaches its sink through the `*mut events_sink` [`events_add_sink`]
/// returned, and nothing else: the fields are the registry's business.
pub struct events_sink {
    name: CString,
    cb: events_cb,
    /// Borrowed from whoever registered the sink. The registry never releases
    /// it; the owner removes the sink before dropping what this points at.
    data: *mut c_void,
    /// Set by a removal that arrived while a fire was running. The sink is
    /// skipped from then on and dropped once the outermost fire returns.
    dead: bool,
    generation: u_int,
}

impl events_sink {
    /// Whether a fire of `name` must call this sink. `generation` is the
    /// counter as it stood when that fire started, so a sink registered during
    /// the fire is not one of its sinks.
    fn wants(&self, name: &CStr, generation: u_int) -> bool {
        !self.dead && self.generation <= generation && self.name.as_c_str() == name
    }
}

/// What a sink is called with: the event name, the payload the dispatcher owns
/// for the duration of the call, and the data the sink was registered with.
///
/// Every sink lives in this crate, so this is an ordinary Rust function rather
/// than a C callback. A sink borrows the payload: it reads items and may add or
/// remove sinks, but the dispatcher frees the payload once the fire is over.
pub type events_cb =
    Option<unsafe fn(*const ::core::ffi::c_char, *mut event_payload, *mut ::core::ffi::c_void)>;
/// Every sink the process has, and what one fire of an event is allowed to see.
struct EventRegistry {
    /// Sinks in the order they were registered, which is the order a fire
    /// calls them in.
    sinks: Vec<Box<events_sink>>,
    /// Stamped onto each new sink, so a fire can tell which sinks already
    /// existed when it started. It wraps, as the counter it replaces did.
    generation: u_int,
    /// How many fires are on the stack. A sink may only be dropped at zero,
    /// because an outer fire may still hold the address of one an inner fire
    /// removed.
    dispatch_depth: u_int,
}

static mut EVENTS: EventRegistry = EventRegistry {
    sinks: Vec::new(),
    generation: 0,
    dispatch_depth: 0,
};

/// The registry, borrowed for one step.
///
/// # Safety
/// A sink callback may add or remove sinks, so no borrow may be held across a
/// call into one. Every caller below takes the borrow, finishes its step, and
/// has dropped it again before any callback runs.
unsafe fn events_registry() -> &'static mut EventRegistry {
    &mut *&raw mut EVENTS
}

/// Registers `cb` for the event called `name`, to be called with `data`.
///
/// `data` stays the caller's: the registry borrows it for as long as the sink
/// is registered, and releases nothing when the sink goes away.
pub(crate) unsafe fn events_add_sink(
    name: *const c_char,
    cb: events_cb,
    data: *mut c_void,
) -> *mut events_sink {
    // Everything that can fail happens before the registry changes, so a
    // refused allocation cannot leave a half-registered sink behind.
    let name = events_own_c_string(CStr::from_ptr(name));
    let registry = events_registry();
    registry
        .sinks
        .try_reserve(1)
        .unwrap_or_else(|_| events_out_of_memory(::core::mem::size_of::<Box<events_sink>>()));
    let generation = registry.generation.wrapping_add(1);
    let mut sink = Box::try_new(events_sink {
        name,
        cb,
        data,
        dead: false,
        generation,
    })
    .unwrap_or_else(|_| events_out_of_memory(::core::mem::size_of::<events_sink>()));

    let handle: *mut events_sink = &raw mut *sink;
    registry.generation = generation;
    registry.sinks.push(sink);
    handle
}

/// Unregisters a sink, which may be one that is running or already removed.
pub(crate) unsafe fn events_remove_sink(es: *mut events_sink) {
    let registry = events_registry();
    let Some(index) = registry
        .sinks
        .iter()
        .position(|sink| ::core::ptr::eq(&raw const **sink, es))
    else {
        return;
    };
    if registry.dispatch_depth != 0 {
        // A fire is still walking the sinks and may hold this one's address,
        // so it only stops being called now and is dropped later.
        registry.sinks[index].dead = true;
        return;
    }
    drop(registry.sinks.remove(index));
}

pub(crate) unsafe fn events_fire(name: *const c_char, ep: *mut event_payload) {
    let generation = events_registry().generation;
    event_payload_set_string(ep, c"event".as_ptr(), |value| value.c_str(name));
    if log_get_level() != 0 as ::core::ffi::c_int {
        event_payload_log(ep, |prefix| {
            prefix.bytes(b"events_fire: ");
            prefix.c_str(name);
            prefix.bytes(b": ");
        });
    }

    events_registry().dispatch_depth += 1;
    events_call_sinks(name, ep, generation);

    let registry = events_registry();
    registry.dispatch_depth -= 1;
    if registry.dispatch_depth == 0 {
        // No fire can still be holding a removed sink's address, so this is
        // the first moment the sinks removed during one can be dropped.
        registry.sinks.retain(|sink| !sink.dead);
    }

    event_payload_free(ep);
}

/// Calls the sinks of `name` that this fire owns, in registration order.
///
/// A callback may register or unregister sinks, so the registry is borrowed
/// only to pick the next sink out and is free again for the call itself. That
/// leaves the walk on an index, which is sound because nothing is dropped or
/// reordered while a fire is running: a removal only marks, and a registration
/// appends a sink the generation stamp then excludes.
unsafe fn events_call_sinks(name: *const c_char, ep: *mut event_payload, generation: u_int) {
    let wanted = CStr::from_ptr(name);
    let mut index = 0;
    loop {
        let call = {
            let registry = events_registry();
            let Some(sink) = registry.sinks.get(index) else {
                return;
            };
            sink.wants(wanted, generation)
                .then_some((sink.cb, sink.data))
        };
        index += 1;
        if let Some((cb, data)) = call {
            cb.expect("non-null function pointer")(name, ep, data);
        }
    }
}

/// How many sinks the registry still holds for `name`, dead ones included.
///
/// Whether a sink was dropped is otherwise invisible from outside, so this is
/// what lets a test tell a removal that reclaimed a sink from one that only
/// stopped calling it.
#[cfg(test)]
unsafe fn events_sink_count(name: &CStr) -> usize {
    events_registry()
        .sinks
        .iter()
        .filter(|sink| sink.name.as_c_str() == name)
        .count()
}
pub(crate) unsafe fn events_fire_client(mut name: *const ::core::ffi::c_char, mut c: *mut client) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    ep = event_payload_create();
    cmd_find_from_client(&raw mut fs, c, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_client(ep, b"client\0".as_ptr() as *const ::core::ffi::c_char, c);
    if !fs.s.is_null() {
        event_payload_set_session(
            ep,
            b"session\0".as_ptr() as *const ::core::ffi::c_char,
            fs.s,
        );
    }
    if !fs.w.is_null() {
        event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, fs.w);
    }
    if !fs.wl.is_null() {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            (*fs.wl).idx,
        );
    } else if fs.idx != -1 as ::core::ffi::c_int {
        event_payload_set_int(
            ep,
            b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
            fs.idx,
        );
    }
    if !fs.wp.is_null() {
        event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, fs.wp);
    }
    events_fire(name, ep);
}
pub(crate) unsafe fn events_fire_session(
    mut name: *const ::core::ffi::c_char,
    mut s: *mut session,
) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    ep = event_payload_create();
    if session_alive(s) != 0 {
        cmd_find_from_session(&raw mut fs, s, 0 as ::core::ffi::c_int);
        event_payload_set_target(ep, &raw mut fs);
    }
    event_payload_set_session(ep, b"session\0".as_ptr() as *const ::core::ffi::c_char, s);
    events_fire(name, ep);
}
pub(crate) unsafe fn events_fire_window(mut name: *const ::core::ffi::c_char, mut w: *mut window) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    ep = event_payload_create();
    cmd_find_from_window(&raw mut fs, w, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_window(ep, b"window\0".as_ptr() as *const ::core::ffi::c_char, w);
    events_fire(name, ep);
}
pub(crate) unsafe fn events_fire_pane(
    mut name: *const ::core::ffi::c_char,
    mut wp: *mut window_pane,
) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    ep = event_payload_create();
    cmd_find_from_pane(&raw mut fs, wp, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_pane(ep, b"pane\0".as_ptr() as *const ::core::ffi::c_char, wp);
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wp).window,
    );
    events_fire(name, ep);
}
pub(crate) unsafe fn events_fire_winlink(
    mut name: *const ::core::ffi::c_char,
    mut wl: *mut winlink,
) {
    let mut ep: *mut event_payload = ::core::ptr::null_mut::<event_payload>();
    let mut fs: cmd_find_state = cmd_find_state {
        flags: 0,
        current: ::core::ptr::null_mut::<cmd_find_state>(),
        s: ::core::ptr::null_mut::<session>(),
        wl: ::core::ptr::null_mut::<winlink>(),
        w: ::core::ptr::null_mut::<window>(),
        wp: ::core::ptr::null_mut::<window_pane>(),
        idx: 0,
    };
    ep = event_payload_create();
    cmd_find_from_winlink(&raw mut fs, wl, 0 as ::core::ffi::c_int);
    event_payload_set_target(ep, &raw mut fs);
    event_payload_set_session(
        ep,
        b"session\0".as_ptr() as *const ::core::ffi::c_char,
        (*wl).session,
    );
    event_payload_set_window(
        ep,
        b"window\0".as_ptr() as *const ::core::ffi::c_char,
        (*wl).window,
    );
    event_payload_set_int(
        ep,
        b"window_index\0".as_ptr() as *const ::core::ffi::c_char,
        (*wl).idx,
    );
    events_fire(name, ep);
}
#[cfg(test)]
mod sink_allocation_tests;

/// What one fire owes its sinks, now that a sink is an ordinary Rust callback.
#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    use crate::events::payload::event_payload_create;

    const EVENT: &CStr = c"events-dispatch-test";

    /// The registry is process-global, so tests that change it take turns.
    static REGISTRY: Mutex<()> = Mutex::new(());

    pub(crate) fn registry_turn() -> MutexGuard<'static, ()> {
        // A test that already failed has nothing left to protect, so a
        // poisoned lock must not turn every later test red as well.
        REGISTRY
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    unsafe fn fire(name: &CStr) {
        events_fire(name.as_ptr(), event_payload_create());
    }

    /// A sink that records that it ran. Every sink of one test is registered
    /// with a `Tagged` pointing at the same log, so a whole fire reads as the
    /// order the tags appear in.
    struct Tagged {
        tag: &'static str,
        log: *mut Vec<&'static str>,
    }

    unsafe fn record_cb(_name: *const c_char, _ep: *mut event_payload, data: *mut c_void) {
        let tagged = &*data.cast::<Tagged>();
        (*tagged.log).push(tagged.tag);
    }

    unsafe fn add_tagged(name: &CStr, tagged: &Tagged) -> *mut events_sink {
        events_add_sink(
            name.as_ptr(),
            Some(record_cb),
            (&raw const *tagged).cast_mut().cast::<c_void>(),
        )
    }

    #[test]
    fn a_fire_calls_the_sinks_of_its_own_name_in_registration_order() {
        const OTHER: &CStr = c"events-order-test-other";
        let event: &CStr = c"events-order-test";

        let _turn = registry_turn();
        let mut log = Vec::new();
        let log = &raw mut log;
        unsafe {
            let first = Tagged { tag: "first", log };
            let second = Tagged { tag: "second", log };
            let elsewhere = Tagged {
                tag: "elsewhere",
                log,
            };

            // Registered out of alphabetical order so the result cannot be
            // read as a sorted one.
            let second_sink = add_tagged(event, &second);
            let first_sink = add_tagged(event, &first);
            let other_sink = add_tagged(OTHER, &elsewhere);

            fire(event);
            assert_eq!(*log, ["second", "first"]);

            // An event nobody registered for reaches nobody, and neither does
            // one whose name only shares a prefix.
            (*log).clear();
            fire(c"events-order-test-unregistered");
            fire(c"events-order-tes");
            assert_eq!(*log, [] as [&str; 0]);

            events_remove_sink(second_sink);
            events_remove_sink(first_sink);
            events_remove_sink(other_sink);
        }
    }

    /// A sink name is bytes up to its first NUL, not text, so it keeps whatever
    /// the caller registered: no name, or one that is not UTF-8.
    #[test]
    fn a_sink_is_matched_by_the_exact_bytes_of_its_name() {
        const EMPTY: &CStr = c"";
        const HIGH_BYTE: &[u8] = b"events-name-test-\xff\0";
        const OTHER_BYTE: &[u8] = b"events-name-test-\xfe\0";

        let _turn = registry_turn();
        let mut log = Vec::new();
        let log = &raw mut log;
        unsafe {
            let high_byte = CStr::from_bytes_with_nul(HIGH_BYTE).expect("one trailing NUL");
            let other_byte = CStr::from_bytes_with_nul(OTHER_BYTE).expect("one trailing NUL");
            let high_tag = Tagged { tag: "high", log };
            let empty_tag = Tagged { tag: "empty", log };

            let high_sink = add_tagged(high_byte, &high_tag);
            let empty_sink = add_tagged(EMPTY, &empty_tag);

            fire(high_byte);
            fire(EMPTY);
            assert_eq!(*log, ["high", "empty"]);

            // The same name with a different final byte is a different event.
            (*log).clear();
            fire(other_byte);
            assert_eq!(*log, [] as [&str; 0]);

            events_remove_sink(high_sink);
            events_remove_sink(empty_sink);
        }
    }

    /// An event fired from inside a sink is a fire of its own: it takes its own
    /// snapshot, so it does call the sinks registered since the outer fire
    /// started.
    #[test]
    fn a_nested_fire_calls_the_sinks_registered_since_the_outer_one_started() {
        const OUTER: &CStr = c"events-nested-test-outer";
        const INNER: &CStr = c"events-nested-test-inner";

        struct Nested {
            log: *mut Vec<&'static str>,
            late: *mut events_sink,
            late_tag: Tagged,
        }

        unsafe fn outer_cb(_name: *const c_char, _ep: *mut event_payload, data: *mut c_void) {
            let state = &mut *data.cast::<Nested>();
            (*state.log).push("outer");
            state.late = add_tagged(INNER, &state.late_tag);
            fire(INNER);
        }

        let _turn = registry_turn();
        let mut log = Vec::new();
        let log = &raw mut log;
        unsafe {
            let early = Tagged { tag: "early", log };
            let mut state = Nested {
                log,
                late: ::core::ptr::null_mut::<events_sink>(),
                late_tag: Tagged { tag: "late", log },
            };

            let early_sink = add_tagged(INNER, &early);
            let outer_sink = events_add_sink(
                OUTER.as_ptr(),
                Some(outer_cb),
                (&raw mut state).cast::<c_void>(),
            );

            fire(OUTER);
            assert_eq!(*log, ["outer", "early", "late"]);

            events_remove_sink(state.late);
            events_remove_sink(early_sink);
            events_remove_sink(outer_sink);
        }
    }

    /// What the sinks of one test event did. Every sink is registered with a
    /// pointer to the same record, so a whole fire can be checked at once.
    struct Dispatch {
        /// The sink `driver_cb` removes from inside the fire it is called in,
        /// cleared once `checker_cb` has looked at it.
        victim: *mut events_sink,
        /// Whether the removed sink was still readable and marked dead later
        /// in the same fire, which is what defers the drop.
        victim_dead_mid_fire: bool,
        /// How many sinks the registry still held for the event at that point.
        /// A removal mid-fire must not have reclaimed one yet.
        sinks_mid_fire: usize,
        /// The sink `driver_cb` adds from inside a fire, which must not see
        /// the event already in flight.
        late: *mut events_sink,
        driver_calls: u32,
        victim_calls: u32,
        late_calls: u32,
    }

    unsafe fn dispatch_of(data: *mut c_void) -> &'static mut Dispatch {
        &mut *data.cast::<Dispatch>()
    }

    /// Removes one sink and adds another, both while the event is dispatching.
    unsafe fn driver_cb(_name: *const c_char, _ep: *mut event_payload, data: *mut c_void) {
        let state = dispatch_of(data);
        state.driver_calls += 1;
        if state.late.is_null() {
            events_remove_sink(state.victim);
            // Removing an already-dead sink is a no-op, not a second drop.
            events_remove_sink(state.victim);
            state.late = events_add_sink(EVENT.as_ptr(), Some(late_cb), data);
        }
    }

    unsafe fn checker_cb(_name: *const c_char, _ep: *mut event_payload, data: *mut c_void) {
        let state = dispatch_of(data);
        if state.victim.is_null() {
            return;
        }
        state.victim_dead_mid_fire = (*state.victim).dead;
        state.sinks_mid_fire = events_sink_count(EVENT);
        state.victim = ::core::ptr::null_mut::<events_sink>();
    }

    unsafe fn victim_cb(_name: *const c_char, _ep: *mut event_payload, data: *mut c_void) {
        dispatch_of(data).victim_calls += 1;
    }

    unsafe fn late_cb(_name: *const c_char, _ep: *mut event_payload, data: *mut c_void) {
        dispatch_of(data).late_calls += 1;
    }

    #[test]
    fn a_fire_skips_sinks_removed_or_added_during_it_and_defers_the_removed_drop() {
        let _turn = registry_turn();
        unsafe {
            let mut state = Dispatch {
                victim: ::core::ptr::null_mut::<events_sink>(),
                victim_dead_mid_fire: false,
                sinks_mid_fire: 0,
                late: ::core::ptr::null_mut::<events_sink>(),
                driver_calls: 0,
                victim_calls: 0,
                late_calls: 0,
            };
            let data = (&raw mut state).cast::<c_void>();

            // Sinks are called in the order they were added, so the driver
            // runs before the sink it removes and before the checker that
            // observes the removal.
            let driver = events_add_sink(EVENT.as_ptr(), Some(driver_cb), data);
            let checker = events_add_sink(EVENT.as_ptr(), Some(checker_cb), data);
            state.victim = events_add_sink(EVENT.as_ptr(), Some(victim_cb), data);

            events_fire(EVENT.as_ptr(), event_payload_create());

            assert_eq!(state.driver_calls, 1);
            assert_eq!(state.victim_calls, 0, "a removed sink was still called");
            assert_eq!(state.late_calls, 0, "a sink added mid-fire saw that fire");
            assert!(
                state.victim_dead_mid_fire,
                "the removed sink was dropped before the fire finished",
            );
            assert_eq!(
                state.sinks_mid_fire, 4,
                "a removal mid-fire reclaimed a sink the fire was still walking",
            );
            assert_eq!(
                events_sink_count(EVENT),
                3,
                "the sink removed mid-fire was not reclaimed when the fire ended",
            );

            events_fire(EVENT.as_ptr(), event_payload_create());

            assert_eq!(state.driver_calls, 2);
            assert_eq!(state.late_calls, 1, "a sink added mid-fire missed the next");
            assert_eq!(state.victim_calls, 0);

            events_remove_sink(state.late);
            events_remove_sink(checker);
            events_remove_sink(driver);
            assert_eq!(
                events_sink_count(EVENT),
                0,
                "a sink outlived the removal of its handle",
            );
        }
    }
}
