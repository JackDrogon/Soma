//! What a control client's teardown does with the monitor set it owns.
//!
//! The set is named by a key rather than held by pointer, so nothing about the
//! key itself says whether the set behind it is still there. The only thing
//! keeping `control_stop` and `control_finalize` from destroying it twice is
//! that whichever runs first takes the key out of the state.

use std::mem::MaybeUninit;

use crate::app::core::CoreState;
use crate::events::monitor::monitor_create_client;
use crate::runtime::deadline::{DeadlineKind, DeadlineOwner};

use super::*;

/// A `client` the teardown paths can read without constructing the rest of
/// one. Dropping the MaybeUninit box releases storage without dropping the
/// partially initialized client.
fn subscribing_client(core: &CoreState, cs: *mut control_state) -> Box<MaybeUninit<client>> {
    let mut storage = Box::new(MaybeUninit::<client>::uninit());
    let c = storage.as_mut_ptr().cast::<client>();
    unsafe {
        std::ptr::write(
            &raw mut (*c).name,
            b"control-subs\0".as_ptr().cast::<core::ffi::c_char>(),
        );
        std::ptr::write(&raw mut (*c).control_state, cs);
        std::ptr::write(&raw mut (*c).core_handle, Some(core.handle()));
        // `control_start` stores the key it gets back here; everything it does
        // around that is about descriptors, which no teardown path consults.
        (*cs).subs = Some(monitor_create_client(c, Some(control_sub_change), NULL));
    }
    storage
}

#[test]
fn control_stop_destroys_the_subscription_set_and_leaves_finalize_nothing() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("control subscription runtime");
    let core = Box::new(CoreState::new());
    let cs = unsafe { control_state_new() };
    let mut storage = subscribing_client(&core, cs);
    let c = storage.as_mut_ptr();
    let key = unsafe { (*cs).subs }.expect("the client was given a subscription set");
    let armed = || unsafe {
        core.handle().is_armed(
            DeadlineOwner::Monitor(key),
            DeadlineKind::MonitorSubscriptions,
        )
    };

    {
        let _entered = runtime.enter();
        unsafe {
            control_add_sub(
                c,
                c"@live".as_ptr(),
                monitor_type::MONITOR_SESSION,
                -1,
                c"#{session_name}".as_ptr(),
            );
        }
    }
    assert!(armed(), "a subscribed set arms its own check");

    unsafe { control_stop(c) };

    assert!(
        unsafe { (*cs).subs }.is_none(),
        "the key goes with the set, so a later teardown has nothing to destroy",
    );
    assert!(
        !armed(),
        "the set was really destroyed, not just forgotten by the state",
    );
    assert_eq!(unsafe { (*cs).lifecycle }, CONTROL_LIFECYCLE_CLOSE_UNOPENED);

    unsafe { drop(Box::from_raw(cs)) };
}
