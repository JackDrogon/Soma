//! What a hook option owns while it monitors, and hands back when it stops.
//!
//! A hook's monitor set is named by a key, so replacing or removing the hook
//! has to destroy the set the old `hooks_monitor` named exactly once: the key
//! is taken when the set goes, and a stale one would otherwise name whatever
//! the registry hands out next.

use std::ffi::{CStr, CString};

use crate::app::core::CoreState;
use crate::config::options::{
    options_create, options_free, options_get_monitor_data, options_get_only,
};
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

use super::*;

const HOOK_NAME: &CStr = c"@monitor-test";

/// The set the hook option currently monitors through.
unsafe fn hook_monitor(oo: *mut options) -> Option<(CoreHandle, MonitorKey)> {
    let o = options_get_only(oo, HOOK_NAME.as_ptr());
    assert!(!o.is_null(), "the hook option was created by the monitor");
    let hm = options_get_monitor_data(o).cast::<hooks_monitor>();
    assert!(!hm.is_null(), "the hook option still monitors");
    (*hm).monitor
}

unsafe fn add_hook_monitor_with_format(core: CoreHandle, oo: *mut options, format: &CStr) {
    let mut fs: cmd_find_state = std::mem::zeroed();
    cmd_find_clear_state(&raw mut fs, 0);
    hooks_monitor_add(
        core,
        ::core::ptr::null_mut::<cmdq_item>(),
        oo,
        HOOK_NAME.as_ptr(),
        monitor_type::MONITOR_SESSION,
        -1,
        format.as_ptr(),
        0,
        &raw mut fs,
        ::core::ptr::null_mut::<session>(),
    );
}

unsafe fn add_hook_monitor(core: CoreHandle, oo: *mut options) {
    add_hook_monitor_with_format(core, oo, c"#{session_name}");
}

#[test]
fn replacing_and_removing_a_hook_monitor_releases_exactly_one_set_each_time() {
    let _options = crate::app::server::server_message_tests::global_options_guard();
    let _events = crate::events::tests::registry_turn();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("hook monitor runtime");
    let _entered = runtime.enter();
    let core = Box::new(CoreState::new());
    let handle = core.handle();
    let oo = unsafe { options_create(::core::ptr::null_mut()) };

    unsafe { add_hook_monitor(handle, oo) };
    let (_, first) = unsafe { hook_monitor(oo) }.expect("the hook monitors through a set");

    unsafe { add_hook_monitor(handle, oo) };
    let (_, second) = unsafe { hook_monitor(oo) }.expect("the replacement monitors too");

    assert_ne!(
        first, second,
        "the replacement got its own set, so the old key must not still name one",
    );
    let armed = |key| unsafe {
        handle.is_armed(
            DeadlineOwner::Monitor(key),
            DeadlineKind::MonitorSubscriptions,
        )
    };
    assert!(!armed(first), "the replaced set released its check");
    assert!(armed(second), "the current set is the one being checked");

    unsafe { hooks_monitor_remove(oo, HOOK_NAME.as_ptr()) };

    assert!(
        !armed(second),
        "removing the hook released the set it was monitoring through",
    );
    let o = unsafe { options_get_only(oo, HOOK_NAME.as_ptr()) };
    assert!(
        unsafe { options_get_monitor_data(o) }.is_null(),
        "the option keeps no pointer to the freed hook monitor",
    );

    unsafe { hooks_monitor_remove(oo, HOOK_NAME.as_ptr()) };

    // Freeing the options while a hook is still monitoring reaches the same
    // teardown through the option entry's own destructor.
    unsafe { add_hook_monitor(handle, oo) };
    let (_, third) = unsafe { hook_monitor(oo) }.expect("the hook monitors again");
    unsafe { options_free(oo) };
    assert!(
        !armed(third),
        "freeing the option released the set it was monitoring through",
    );
}

/// What the readers see of a format the hook monitor now owns itself: the same
/// bytes and terminator a borrowed C string had, for as long as that hook is
/// the option's, and nothing at all once it is not.
#[test]
fn a_hook_reports_its_own_format_until_it_is_replaced_or_removed() {
    let _options = crate::app::server::server_message_tests::global_options_guard();
    let _events = crate::events::tests::registry_turn();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("hook monitor format runtime");
    let _entered = runtime.enter();
    let core = Box::new(CoreState::new());
    let handle = core.handle();
    let oo = unsafe { options_create(::core::ptr::null_mut()) };

    // An embedded NUL cannot reach here: the format arrives as a C string.
    const FIRST: &CStr = c"#{session_name}";
    const SECOND: &CStr = c"#{pane_dead}";

    unsafe { add_hook_monitor_with_format(handle, oo, FIRST) };
    let o = unsafe { options_get_only(oo, HOOK_NAME.as_ptr()) };
    assert_eq!(
        unsafe { read_format(o) }.as_deref(),
        Some(FIRST),
        "the hook reports the format it was given, byte for byte",
    );
    assert_eq!(
        unsafe { read_to_string(o) }.as_deref(),
        Some(c"@monitor-test::#{session_name}"),
        "a session monitor prints as name::format",
    );

    unsafe { add_hook_monitor_with_format(handle, oo, SECOND) };
    assert_eq!(
        unsafe { read_format(o) }.as_deref(),
        Some(SECOND),
        "the replacement reports its own format, not the freed one",
    );

    unsafe { hooks_monitor_remove(oo, HOOK_NAME.as_ptr()) };
    assert_eq!(
        unsafe { read_format(o) },
        None,
        "a removed hook reports no subscription",
    );
    assert_eq!(
        unsafe { read_to_string(o) },
        None,
        "a removed hook has no value to print",
    );

    unsafe { options_free(oo) };
}

/// The format `hooks_monitor_get` hands back, copied out while it is still
/// borrowed from the hook.
unsafe fn read_format(o: *mut options_entry) -> Option<CString> {
    let mut r#type = monitor_type::MONITOR_SESSION;
    let mut id = 0;
    let mut format = ::core::ptr::null::<::core::ffi::c_char>();
    if hooks_monitor_get(o, &raw mut r#type, &raw mut id, &raw mut format) == 0 {
        return None;
    }
    assert!(
        r#type == monitor_type::MONITOR_SESSION,
        "the hook reports the type it was added with",
    );
    assert_eq!(id, -1, "the hook's id");
    Some(CStr::from_ptr(format).to_owned())
}

/// The printed value, which the caller owns and frees as it always did.
unsafe fn read_to_string(o: *mut options_entry) -> Option<CString> {
    let value = hooks_monitor_to_string(o);
    if value.is_null() {
        return None;
    }
    let owned = CStr::from_ptr(value).to_owned();
    free(value as *mut ::core::ffi::c_void);
    Some(owned)
}

#[cfg(test)]
#[path = "hooks_monitor_allocation_tests.rs"]
mod hooks_monitor_allocation_tests;
