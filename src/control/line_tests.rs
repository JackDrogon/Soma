use super::{
    DeferredLines, OpaqueBox, control_append_block, control_block, control_build_line,
    control_free_block, control_guard_line, control_log_precision, control_owned_payload,
    control_reply_charge, control_state, control_state_new, control_take_block_line, size_t,
};
use std::mem::size_of;

#[test]
fn guard_lines_spell_the_command_identity_the_way_the_protocol_does() {
    assert_eq!(
        control_guard_line(b"begin", 1_700_000_000, 3, 1),
        b"%begin 1700000000 3 1"
    );
    assert_eq!(control_guard_line(b"end", 0, 0, 0), b"%end 0 0 0");
    // The time is signed and the number unsigned, as the guard's own arguments
    // are; neither is reformatted on the way out.
    assert_eq!(
        control_guard_line(b"error", -1, 4_294_967_295, -2),
        b"%error -1 4294967295 -2"
    );
}

#[test]
fn lines_keep_raw_bytes_that_are_not_utf8() {
    let line = control_build_line(|line| {
        line.bytes(b"%output %1 ");
        line.bytes(b"\xff\xfe\x80");
    });

    assert_eq!(line, b"%output %1 \xff\xfe\x80");
}

#[test]
fn a_line_ends_at_its_first_nul_and_never_arrives_half_built() {
    let line = control_build_line(|line| {
        line.bytes(b"kept");
        line.bytes(b"\0dropped");
        line.bytes(b" also dropped");
    });

    assert_eq!(line, b"kept");
    // Only the surviving bytes are charged against the reply budget, plus the
    // terminator upstream measured.
    assert_eq!(control_reply_charge(&line), 5);
}

#[test]
fn an_empty_line_still_costs_its_terminator() {
    let line = control_build_line(|line| line.bytes(b"\0"));

    assert!(line.is_empty());
    assert_eq!(control_reply_charge(&line), 1);
}

/// A `control_state` built and released exactly the way `control_start` and
/// `control_finalize` do it: one owning allocation that takes its queue, its
/// blocks and their lines down with it.
pub(super) struct OwnedControlState(pub(super) *mut control_state);

impl OwnedControlState {
    pub(super) fn new() -> Self {
        Self(unsafe { control_state_new() })
    }

    /// Queues one reply block the way `control_write_line` does, charge included.
    unsafe fn push_reply(&self, line: Vec<u8>) -> *mut control_block {
        let cs = self.0;
        let charge = control_reply_charge(&line);
        let cb = control_append_block(cs, 0 as size_t, Some(line));
        (*cs).queued_reply_bytes = (*cs).queued_reply_bytes.wrapping_add(charge);
        cb
    }
}

impl Drop for OwnedControlState {
    fn drop(&mut self) {
        unsafe {
            let mut cb = (*self.0).all_blocks.tqh_first;
            while !cb.is_null() {
                let next = (*cb).all_entry.tqe_next;
                control_free_block(self.0, cb);
                cb = next;
            }
            drop(Box::from_raw(self.0));
        }
    }
}

#[test]
fn a_native_line_handle_stays_one_pointer_wide_inside_the_declared_struct() {
    // The state and its blocks are still reached by pointer from generated
    // `extern` declarations, so an owning handle must not change the field's
    // width or the struct's layout.
    assert_eq!(
        size_of::<Option<OpaqueBox<Vec<u8>>>>(),
        size_of::<*mut core::ffi::c_void>()
    );
    assert_eq!(
        size_of::<OpaqueBox<DeferredLines>>(),
        size_of::<*mut core::ffi::c_void>()
    );
}

#[test]
fn an_output_block_carries_no_line() {
    let state = OwnedControlState::new();
    unsafe {
        let cb = control_append_block(state.0, 12 as size_t, None);
        assert_eq!((*cb).size, 12);
        assert!((*cb).line.is_none());
        assert!(control_take_block_line(cb).is_none());
    }
}

#[test]
fn a_block_gives_up_its_line_once_and_keeps_the_bytes_intact() {
    let state = OwnedControlState::new();
    unsafe {
        let cb = state.push_reply(b"%begin 1 2 3".to_vec());

        let taken = control_take_block_line(cb).expect("block was queued with a line");
        assert_eq!(taken, b"%begin 1 2 3");
        // The block no longer owns it, so a second release cannot double free.
        assert!(control_take_block_line(cb).is_none());

        control_free_block(state.0, cb);
    }
}

#[test]
fn freeing_a_block_that_still_holds_its_line_refunds_the_charge() {
    let state = OwnedControlState::new();
    unsafe {
        let cb = state.push_reply(b"%output %1 hi".to_vec());
        assert_eq!(
            (*state.0).queued_reply_bytes,
            control_reply_charge(b"%output %1 hi")
        );

        // Releases the line it still owns and gives the budget back.
        control_free_block(state.0, cb);

        assert_eq!((*state.0).queued_reply_bytes, 0);
        assert!((*state.0).all_blocks.tqh_first.is_null());
    }
}

#[test]
fn deferred_notifications_are_released_with_the_state_that_owns_them() {
    let state = OwnedControlState::new();
    unsafe {
        (*state.0).deferred.push_back(b"%window-add @1".to_vec());
        (*state.0)
            .deferred
            .push_back(b"%unlinked-window-add @2".to_vec());

        // What `control_flush_deferred` takes: the batch in production order,
        // leaving the queue usable for whatever the flush itself writes.
        let flushed: Vec<Vec<u8>> = core::mem::take(&mut *(*state.0).deferred)
            .into_iter()
            .collect();

        assert_eq!(
            flushed,
            vec![
                b"%window-add @1".to_vec(),
                b"%unlinked-window-add @2".to_vec()
            ]
        );
        assert!((*state.0).deferred.is_empty());
    }
    // Dropping the state releases the queue with it; under Miri or a leak
    // checker this is the half a raw `free()` on its own would have skipped.
    drop(state);
}

#[test]
fn every_line_a_control_client_still_holds_is_counted_once_with_its_storage() {
    let state = OwnedControlState::new();
    unsafe {
        assert_eq!(control_owned_payload(state.0), (0, 0));

        let deferred = b"%window-add @1".to_vec();
        let queued = b"%begin 1 2 3".to_vec();
        let expected = (
            deferred.len() + queued.len(),
            deferred.capacity() + queued.capacity(),
        );
        (*state.0).deferred.push_back(deferred);
        state.push_reply(queued);

        assert_eq!(control_owned_payload(state.0), expected);
    }
}

#[test]
fn a_deferred_line_handed_to_a_block_is_not_counted_on_both_sides() {
    let state = OwnedControlState::new();
    unsafe {
        (*state.0).deferred.push_back(b"%window-add @1".to_vec());
        let held = control_owned_payload(state.0);

        // What the guard block's flush does with each line it releases.
        let line = (*state.0).deferred.pop_front().expect("line was deferred");
        state.push_reply(line);

        assert_eq!(control_owned_payload(state.0), held);
    }
}

#[test]
fn an_output_block_leaves_its_bytes_to_the_pane_that_still_holds_them() {
    let state = OwnedControlState::new();
    unsafe {
        control_append_block(state.0, 4096 as size_t, None);

        assert_eq!(control_owned_payload(state.0), (0, 0));
    }
}

#[test]
fn flushing_and_finalising_release_every_line_the_client_held() {
    let state = OwnedControlState::new();
    unsafe {
        (*state.0).deferred.push_back(b"%window-add @1".to_vec());
        let cb = state.push_reply(b"%begin 1 2 3".to_vec());

        // A flushed block gives its line and its budget back.
        control_free_block(state.0, cb);
        assert_eq!((*state.0).queued_reply_bytes, 0);

        // What finalize is left with, and takes down with the state.
        assert_eq!(control_owned_payload(state.0), (14, 14));
    }
}

#[test]
fn a_logged_line_never_asks_printf_for_a_negative_precision() {
    // `%.*s` reads a negative precision as "no precision" and would then run
    // past a buffer that carries no terminator.
    assert_eq!(control_log_precision(0), 0);
    assert_eq!(control_log_precision(14), 14);
    // A length no `int` can hold truncates instead of wrapping negative.
    assert_eq!(control_log_precision(usize::MAX), core::ffi::c_int::MAX);
}
