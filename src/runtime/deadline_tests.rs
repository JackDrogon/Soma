use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use tokio::runtime::{Builder, Runtime};
use tokio::time::{Instant, advance};

use crate::mux::model::ClientKey;
use crate::runtime::slots::GenerationalKey;

use super::*;

struct NoopWake;

impl Wake for NoopWake {
    fn wake(self: Arc<Self>) {}
}

fn paused_runtime() -> Runtime {
    Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .expect("failed to build paused deadline runtime")
}

fn client(slot: u32) -> ClientKey {
    ClientKey::from_parts(slot, 1).expect("test client identity is nonzero")
}

fn order(rank: u32) -> DeadlineDispatchOrder {
    DeadlineDispatchOrder::new(rank).expect("test dispatch rank is nonzero")
}

fn poll_ready(deadlines: &mut Deadlines) -> Poll<()> {
    let waker = Waker::from(Arc::new(NoopWake));
    let mut context = Context::from_waker(&waker);
    deadlines.poll_ready(&mut context)
}

fn dispatch_due_turn(
    deadlines: &mut Deadlines,
    now: Instant,
    budget: usize,
    mut dispatch: impl FnMut(&mut Deadlines, DueDeadline),
) -> usize {
    let revision_cutoff = deadlines.revision_cutoff();
    let mut dispatched = 0;
    while dispatched < budget {
        let Some(due) = deadlines.pop_due(now, revision_cutoff) else {
            break;
        };
        dispatch(deadlines, due);
        dispatched += 1;
    }
    dispatched
}

#[test]
fn registration_failures_leave_no_record_or_identity_history() {
    let runtime = paused_runtime();
    let _entered = runtime.enter();
    let now = Instant::now();
    let owner = DeadlineOwner::Client(client(1));
    let mut deadlines = Deadlines::default();

    assert_eq!(
        deadlines.try_register(owner, DeadlineKind::SessionLock, order(1), now),
        Err(DeadlineRegistrationError::InvalidOwner)
    );
    deadlines.fail_next_allocation_for_test(AllocationStage::Record);
    assert_eq!(
        deadlines.try_register(owner, DeadlineKind::ClientOverlay, order(1), now),
        Err(DeadlineRegistrationError::OutOfMemory)
    );
    assert!(deadlines.is_empty());
    assert_eq!(deadlines.next_deadline(), None);

    deadlines.fail_next_allocation_for_test(AllocationStage::Sleep);
    assert_eq!(
        deadlines.try_register(owner, DeadlineKind::ClientOverlay, order(1), now),
        Err(DeadlineRegistrationError::OutOfMemory)
    );
    assert!(deadlines.is_empty());
    assert_eq!(deadlines.sleep_address_for_test(), None);

    let revision = deadlines
        .try_register(owner, DeadlineKind::ClientOverlay, order(1), now)
        .expect("registration after injected failures failed");
    assert_eq!(revision.get(), 1);
    assert_eq!(
        deadlines
            .record_for_test(owner, DeadlineKind::ClientOverlay)
            .expect("successful registration left no record")
            .dispatch_order,
        order(1)
    );
}

#[test]
fn existing_reset_is_allocation_free_and_keeps_dispatch_order_and_sleep() {
    let runtime = paused_runtime();
    let _entered = runtime.enter();
    let now = Instant::now();
    let owner = DeadlineOwner::Client(client(1));
    let mut deadlines = Deadlines::default();
    let first = deadlines
        .try_register(
            owner,
            DeadlineKind::ClientStatus,
            order(7),
            now + Duration::from_secs(20),
        )
        .expect("initial registration failed");
    let first_record = *deadlines
        .record_for_test(owner, DeadlineKind::ClientStatus)
        .expect("initial record disappeared");
    let sleep = deadlines
        .sleep_address_for_test()
        .expect("initial registration created no sleep");

    deadlines.fail_next_allocation_for_test(AllocationStage::Record);
    let reset = deadlines
        .try_register(
            owner,
            DeadlineKind::ClientStatus,
            order(7),
            now + Duration::from_secs(5),
        )
        .expect("existing reset consulted the allocation seam");
    let reset_record = deadlines
        .record_for_test(owner, DeadlineKind::ClientStatus)
        .expect("reset removed the record");
    assert_eq!(reset.get(), first.get() + 1);
    assert_eq!(reset_record.dispatch_order, first_record.dispatch_order);
    assert_eq!(deadlines.sleep_address_for_test(), Some(sleep));
    assert_eq!(
        deadlines.next_deadline(),
        Some(now + Duration::from_secs(5))
    );

    let other = DeadlineOwner::Client(client(2));
    assert_eq!(
        deadlines.try_register(other, DeadlineKind::ClientStatus, order(8), now),
        Err(DeadlineRegistrationError::OutOfMemory),
        "reset consumed the pending allocation failure"
    );
    assert_eq!(deadlines.len(), 1);
}

#[test]
fn cancel_and_owner_destruction_remove_immediately_without_allocating() {
    let runtime = paused_runtime();
    let _entered = runtime.enter();
    let now = Instant::now();
    let owner = DeadlineOwner::Client(client(1));
    let survivor = DeadlineOwner::Client(client(2));
    let mut deadlines = Deadlines::default();
    for (target, kind, dispatch_order, delay) in [
        (owner, DeadlineKind::ClientOverlay, order(1), 1),
        (owner, DeadlineKind::ClientStatus, order(2), 2),
        (survivor, DeadlineKind::ClientMessage, order(3), 3),
    ] {
        deadlines
            .try_register(
                target,
                kind,
                dispatch_order,
                now + Duration::from_secs(delay),
            )
            .expect("test deadline registration failed");
    }

    deadlines.fail_next_allocation_for_test(AllocationStage::Record);
    assert!(deadlines.cancel(owner, DeadlineKind::ClientOverlay));
    assert_eq!(deadlines.remove_owner(owner), 1);
    assert_eq!(deadlines.len(), 1);
    assert!(
        deadlines
            .record_for_test(survivor, DeadlineKind::ClientMessage)
            .is_some()
    );
    assert_eq!(
        deadlines.next_deadline(),
        Some(now + Duration::from_secs(3))
    );

    assert_eq!(
        deadlines.try_register(
            DeadlineOwner::Client(client(3)),
            DeadlineKind::ClientMessage,
            order(1),
            now,
        ),
        Err(DeadlineRegistrationError::OutOfMemory),
        "cancel or owner removal consumed the pending allocation failure"
    );
}

#[test]
fn one_sleep_tracks_the_earliest_deadline_after_reset_and_cancel() {
    let runtime = paused_runtime();
    let start = {
        let _entered = runtime.enter();
        Instant::now()
    };
    let later = DeadlineOwner::Client(client(1));
    let earlier = DeadlineOwner::Client(client(2));
    let mut deadlines = Deadlines::default();
    {
        let _entered = runtime.enter();
        deadlines
            .try_register(
                later,
                DeadlineKind::ClientMessage,
                order(2),
                start + Duration::from_secs(20),
            )
            .unwrap();
        deadlines
            .try_register(
                earlier,
                DeadlineKind::ClientMessage,
                order(1),
                start + Duration::from_secs(5),
            )
            .unwrap();
    }
    let sleep = deadlines.sleep_address_for_test().unwrap();
    assert_eq!(
        deadlines.next_deadline(),
        Some(start + Duration::from_secs(5))
    );
    assert_eq!(poll_ready(&mut deadlines), Poll::Pending);

    assert!(deadlines.cancel(earlier, DeadlineKind::ClientMessage));
    assert_eq!(deadlines.sleep_address_for_test(), Some(sleep));
    assert_eq!(
        deadlines.next_deadline(),
        Some(start + Duration::from_secs(20))
    );
    runtime.block_on(advance(Duration::from_secs(5)));
    assert_eq!(poll_ready(&mut deadlines), Poll::Pending);
    runtime.block_on(advance(Duration::from_secs(15)));
    assert_eq!(poll_ready(&mut deadlines), Poll::Ready(()));
}

#[test]
fn empty_table_never_polls_a_retained_expired_sleep() {
    let runtime = paused_runtime();
    let _entered = runtime.enter();
    let owner = DeadlineOwner::Role;
    let mut deadlines = Deadlines::default();
    deadlines
        .try_register(owner, DeadlineKind::Redraw, order(1), Instant::now())
        .unwrap();
    let sleep = deadlines.sleep_address_for_test().unwrap();

    assert!(deadlines.cancel(owner, DeadlineKind::Redraw));
    assert!(deadlines.is_empty());
    assert_eq!(deadlines.next_deadline(), None);
    assert_eq!(deadlines.sleep_address_for_test(), Some(sleep));
    assert_eq!(poll_ready(&mut deadlines), Poll::Pending);
}

#[test]
fn due_dispatch_is_bounded_and_uses_deadline_then_owner_order() {
    let runtime = paused_runtime();
    let _entered = runtime.enter();
    let now = Instant::now();
    let later_first = DeadlineOwner::Client(client(1));
    let earlier = DeadlineOwner::Client(client(2));
    let later_second = DeadlineOwner::Client(client(3));
    let mut deadlines = Deadlines::default();
    for (owner, dispatch_order, delay) in [
        (later_first, order(2), 20),
        (earlier, order(3), 10),
        (later_second, order(1), 20),
    ] {
        deadlines
            .try_register(
                owner,
                DeadlineKind::ClientMessage,
                dispatch_order,
                now + Duration::from_secs(delay),
            )
            .unwrap();
    }

    let mut first_turn = Vec::new();
    assert_eq!(
        dispatch_due_turn(
            &mut deadlines,
            now + Duration::from_secs(20),
            2,
            |_, due| {
                first_turn.push((due.owner, due.revision.get()));
            },
        ),
        2
    );
    assert_eq!(first_turn, [(earlier, 2), (later_second, 3)]);
    assert_eq!(deadlines.len(), 1);
    assert_eq!(
        deadlines.next_deadline(),
        Some(now + Duration::from_secs(20))
    );

    let mut second_turn = Vec::new();
    assert_eq!(
        dispatch_due_turn(
            &mut deadlines,
            now + Duration::from_secs(20),
            1,
            |_, due| {
                second_turn.push(due.owner);
            },
        ),
        1
    );
    assert_eq!(second_turn, [later_first]);
    assert!(deadlines.is_empty());
}

#[test]
fn cancel_and_rearm_preserve_owner_assigned_order() {
    let runtime = paused_runtime();
    let _entered = runtime.enter();
    let now = Instant::now();
    let first = DeadlineOwner::Client(client(1));
    let second = DeadlineOwner::Client(client(2));
    let mut deadlines = Deadlines::default();
    deadlines
        .try_register(first, DeadlineKind::ClientMessage, order(1), now)
        .unwrap();
    deadlines
        .try_register(second, DeadlineKind::ClientMessage, order(2), now)
        .unwrap();

    assert!(deadlines.cancel(first, DeadlineKind::ClientMessage));
    deadlines
        .try_register(first, DeadlineKind::ClientMessage, order(1), now)
        .unwrap();

    let mut dispatched = Vec::new();
    assert_eq!(
        dispatch_due_turn(&mut deadlines, now, 2, |_, due| dispatched.push(due.owner)),
        2
    );
    assert_eq!(dispatched, [first, second]);
}

#[test]
fn dispatch_can_cancel_another_due_owner_before_its_callback() {
    let runtime = paused_runtime();
    let _entered = runtime.enter();
    let now = Instant::now();
    let first = DeadlineOwner::Client(client(1));
    let cancelled = DeadlineOwner::Client(client(2));
    let survivor = DeadlineOwner::Client(client(3));
    let mut deadlines = Deadlines::default();
    for (owner, dispatch_order) in [
        (first, order(1)),
        (cancelled, order(2)),
        (survivor, order(3)),
    ] {
        deadlines
            .try_register(owner, DeadlineKind::ClientMessage, dispatch_order, now)
            .unwrap();
    }

    let mut dispatched = Vec::new();
    assert_eq!(
        dispatch_due_turn(&mut deadlines, now, 3, |deadlines, due| {
            dispatched.push(due.owner);
            if due.owner == first {
                assert!(deadlines.cancel(cancelled, DeadlineKind::ClientMessage));
            }
        }),
        2
    );
    assert_eq!(dispatched, [first, survivor]);
    assert!(deadlines.is_empty());
}

#[test]
fn callback_rearm_preserves_owner_assigned_order() {
    let runtime = paused_runtime();
    let _entered = runtime.enter();
    let now = Instant::now();
    let first = DeadlineOwner::Client(client(1));
    let second = DeadlineOwner::Client(client(2));
    let mut deadlines = Deadlines::default();
    deadlines
        .try_register(first, DeadlineKind::ClientMessage, order(1), now)
        .unwrap();
    deadlines
        .try_register(second, DeadlineKind::ClientMessage, order(2), now)
        .unwrap();

    let mut first_turn = Vec::new();
    assert_eq!(
        dispatch_due_turn(&mut deadlines, now, 1, |deadlines, due| {
            first_turn.push(due.owner);
            deadlines
                .try_register(first, DeadlineKind::ClientMessage, order(1), now)
                .expect("callback rearm failed");
        }),
        1
    );
    assert_eq!(first_turn, [first]);

    let mut second_turn = Vec::new();
    assert_eq!(
        dispatch_due_turn(&mut deadlines, now, 2, |_, due| second_turn.push(due.owner)),
        2
    );
    assert_eq!(second_turn, [first, second]);
}

#[test]
fn rearm_during_dispatch_is_deferred_to_the_next_bounded_turn() {
    let runtime = paused_runtime();
    let _entered = runtime.enter();
    let now = Instant::now();
    let mut deadlines = Deadlines::default();
    deadlines
        .try_register(DeadlineOwner::Role, DeadlineKind::ServerTidy, order(1), now)
        .unwrap();
    deadlines
        .try_register(DeadlineOwner::Role, DeadlineKind::Redraw, order(2), now)
        .unwrap();

    let mut first_turn = Vec::new();
    assert_eq!(
        dispatch_due_turn(&mut deadlines, now, 8, |deadlines, due| {
            first_turn.push(due.kind);
            if due.kind == DeadlineKind::ServerTidy {
                deadlines
                    .try_register(DeadlineOwner::Role, DeadlineKind::Redraw, order(2), now)
                    .expect("in-dispatch rearm failed");
            }
        }),
        1
    );
    assert_eq!(first_turn, [DeadlineKind::ServerTidy]);
    assert_eq!(deadlines.len(), 1);

    let mut second_turn = Vec::new();
    assert_eq!(
        dispatch_due_turn(&mut deadlines, now, 8, |_, due| second_turn.push(due.kind)),
        1
    );
    assert_eq!(second_turn, [DeadlineKind::Redraw]);
    assert!(deadlines.is_empty());
}
