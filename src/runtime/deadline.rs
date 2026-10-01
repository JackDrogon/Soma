use std::alloc::AllocError;
use std::future::Future;
use std::num::NonZeroU32;
use std::num::NonZeroU64;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::time::{Instant, Sleep, sleep_until};

use super::identity::{IoEpoch, ResourceId};
use crate::mux::model::{ClientKey, MonitorKey, PaneKey, RunShellKey, SessionKey, WindowKey};

macro_rules! deadline_owner_key {
    ($name:ident) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        #[repr(transparent)]
        pub(crate) struct $name(NonZeroU64);

        impl $name {
            pub(crate) const fn new(value: u64) -> Option<Self> {
                match NonZeroU64::new(value) {
                    Some(value) => Some(Self(value)),
                    None => None,
                }
            }
        }
    };
}

deadline_owner_key!(ModeInstance);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum DeadlineOwner {
    Role,
    Client(ClientKey),
    Session(SessionKey),
    Window(WindowKey),
    Pane(PaneKey),
    Input(InputDeadlineOwner),
    Tty {
        resource: ResourceId,
        epoch: IoEpoch,
    },
    UiMode {
        pane: PaneKey,
        instance: ModeInstance,
    },
    Monitor(MonitorKey),
    RunShell(RunShellKey),
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
#[repr(transparent)]
pub(crate) struct InputDeadlineOwner(NonZeroU64);

impl InputDeadlineOwner {
    pub(crate) const fn new(value: u64) -> Option<Self> {
        match NonZeroU64::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum DeadlineKind {
    ServerTidy,
    ClientOverlay,
    ClientKeyRepeat,
    ClientClick,
    ClientExit,
    ClientStatus,
    ClientMessage,
    ClientFormatCycle,
    Redraw,
    PaneResize,
    SessionLock,
    WindowSilenceAlert,
    AlertsDispatch,
    WindowName,
    WindowOffset,
    PaneSynchronizedOutput,
    PaneScrollbar,
    InputGround,
    InputRequest,
    TtyKey,
    TtyStart,
    TtyClipboard,
    TtyBlock,
    DisplayPanes,
    WindowClock,
    CopyDrag,
    CopyRefresh,
    MonitorSubscriptions,
    RunShell,
}

impl DeadlineKind {
    fn belongs_to(self, owner: DeadlineOwner) -> bool {
        use DeadlineKind::*;
        use DeadlineOwner::*;

        matches!(
            (self, owner),
            (ServerTidy | Redraw | AlertsDispatch, Role)
                | (
                    ClientOverlay
                        | ClientKeyRepeat
                        | ClientClick
                        | ClientExit
                        | ClientStatus
                        | ClientMessage
                        | ClientFormatCycle,
                    Client(_)
                )
                | (SessionLock, Session(_))
                | (WindowSilenceAlert | WindowName | WindowOffset, Window(_))
                | (PaneResize | PaneSynchronizedOutput | PaneScrollbar, Pane(_))
                | (InputGround | InputRequest, Input(_))
                | (TtyKey | TtyStart | TtyClipboard | TtyBlock, Tty { .. })
                | (DisplayPanes | WindowClock | CopyDrag | CopyRefresh, UiMode { .. })
                | (MonitorSubscriptions, Monitor(_))
                | (DeadlineKind::RunShell, DeadlineOwner::RunShell(_))
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct DeadlineRevision(u64);

impl DeadlineRevision {
    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(transparent)]
pub(crate) struct DeadlineDispatchOrder(NonZeroU32);

impl DeadlineDispatchOrder {
    pub(crate) const fn new(rank: u32) -> Option<Self> {
        match NonZeroU32::new(rank) {
            Some(rank) => Some(Self(rank)),
            None => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct DueDeadline {
    pub(crate) owner: DeadlineOwner,
    pub(crate) kind: DeadlineKind,
    pub(crate) revision: DeadlineRevision,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DeadlineRegistrationError {
    InvalidOwner,
    OutOfMemory,
    RevisionExhausted,
}

#[derive(Clone, Copy, Debug)]
struct DeadlineRecord {
    deadline: Instant,
    owner: DeadlineOwner,
    revision: DeadlineRevision,
    kind: DeadlineKind,
    // The domain owner retains its own stable rank and supplies it on every
    // arm, so disarm/rearm does not invent a new equal-deadline order.
    dispatch_order: DeadlineDispatchOrder,
}

pub(crate) struct Deadlines {
    records: Vec<DeadlineRecord>,
    sleep: Option<Pin<Box<Sleep>>>,
    last_revision: u64,
    #[cfg(test)]
    fail_allocation: std::cell::Cell<Option<AllocationStage>>,
}

impl Default for Deadlines {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            sleep: None,
            last_revision: 0,
            #[cfg(test)]
            fail_allocation: std::cell::Cell::new(None),
        }
    }
}

impl Deadlines {
    pub(crate) fn try_register(
        &mut self,
        owner: DeadlineOwner,
        kind: DeadlineKind,
        dispatch_order: DeadlineDispatchOrder,
        deadline: Instant,
    ) -> Result<DeadlineRevision, DeadlineRegistrationError> {
        if !kind.belongs_to(owner) {
            return Err(DeadlineRegistrationError::InvalidOwner);
        }

        let revision = self.next_revision()?;
        if let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.owner == owner && record.kind == kind)
        {
            record.deadline = deadline;
            record.revision = revision;
            record.dispatch_order = dispatch_order;
            self.last_revision = revision.get();
            self.reset_sleep_to_earliest();
            return Ok(revision);
        }

        self.reserve_record()?;
        let sleep = if self
            .sleep
            .is_none()
        {
            Some(self.allocate_sleep(deadline)?)
        } else {
            None
        };

        if let Some(sleep) = sleep {
            self.sleep = Some(sleep);
        }
        self.records
            .push(DeadlineRecord {
                deadline,
                owner,
                revision,
                kind,
                dispatch_order,
            });
        self.last_revision = revision.get();
        self.reset_sleep_to_earliest();
        Ok(revision)
    }

    pub(crate) fn cancel(&mut self, owner: DeadlineOwner, kind: DeadlineKind) -> bool {
        let Some(index) = self
            .records
            .iter()
            .position(|record| record.owner == owner && record.kind == kind)
        else {
            return false;
        };
        self.records
            .swap_remove(index);
        self.reset_sleep_to_earliest();
        true
    }

    pub(crate) fn remove_owner(&mut self, owner: DeadlineOwner) -> usize {
        let before = self
            .records
            .len();
        let mut index = 0;
        while index
            < self
                .records
                .len()
        {
            if self.records[index].owner == owner {
                self.records
                    .swap_remove(index);
            } else {
                index += 1;
            }
        }
        let removed = before
            - self
                .records
                .len();
        if removed != 0 {
            self.reset_sleep_to_earliest();
        }
        removed
    }

    pub(crate) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        if self
            .records
            .is_empty()
        {
            return Poll::Pending;
        }
        let Some(sleep) = self
            .sleep
            .as_mut()
        else {
            return Poll::Pending;
        };
        Future::poll(sleep.as_mut(), cx)
    }

    pub(crate) fn revision_cutoff(&self) -> DeadlineRevision {
        DeadlineRevision(self.last_revision)
    }

    pub(crate) fn pop_due(&mut self, now: Instant, revision_cutoff: DeadlineRevision) -> Option<DueDeadline> {
        let index = self.earliest_due_index(now, revision_cutoff)?;
        let record = self
            .records
            .swap_remove(index);
        self.reset_sleep_to_earliest();
        Some(DueDeadline {
            owner: record.owner,
            kind: record.kind,
            revision: record.revision,
        })
    }

    pub(crate) fn is_armed(&self, owner: DeadlineOwner, kind: DeadlineKind) -> bool {
        self.records
            .iter()
            .any(|record| record.owner == owner && record.kind == kind)
    }

    fn next_revision(&self) -> Result<DeadlineRevision, DeadlineRegistrationError> {
        self.last_revision
            .checked_add(1)
            .map(DeadlineRevision)
            .ok_or(DeadlineRegistrationError::RevisionExhausted)
    }

    fn reserve_record(&mut self) -> Result<(), DeadlineRegistrationError> {
        self.check_allocation(AllocationStage::Record)?;
        self.records
            .try_reserve(1)
            .map_err(|_| DeadlineRegistrationError::OutOfMemory)
    }

    fn allocate_sleep(&self, deadline: Instant) -> Result<Pin<Box<Sleep>>, DeadlineRegistrationError> {
        self.check_allocation(AllocationStage::Sleep)?;
        Box::try_new(sleep_until(deadline))
            .map(Pin::from)
            .map_err(|AllocError| DeadlineRegistrationError::OutOfMemory)
    }

    fn reset_sleep_to_earliest(&mut self) {
        let Some(index) = self.earliest_index() else {
            return;
        };
        let deadline = self.records[index].deadline;
        self.sleep
            .as_mut()
            .expect("nonempty deadline table has no sleep")
            .as_mut()
            .reset(deadline);
    }

    fn earliest_index(&self) -> Option<usize> {
        self.records
            .iter()
            .enumerate()
            .min_by_key(|(_, record)| (record.deadline, record.dispatch_order))
            .map(|(index, _)| index)
    }

    fn earliest_due_index(&self, now: Instant, revision_cutoff: DeadlineRevision) -> Option<usize> {
        self.records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.deadline <= now && record.revision <= revision_cutoff)
            .min_by_key(|(_, record)| (record.deadline, record.dispatch_order))
            .map(|(index, _)| index)
    }

    #[cfg(not(test))]
    fn check_allocation(&self, _stage: AllocationStage) -> Result<(), DeadlineRegistrationError> {
        Ok(())
    }

    #[cfg(test)]
    fn check_allocation(&self, stage: AllocationStage) -> Result<(), DeadlineRegistrationError> {
        if self
            .fail_allocation
            .get()
            == Some(stage)
        {
            self.fail_allocation
                .set(None);
            Err(DeadlineRegistrationError::OutOfMemory)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AllocationStage {
    Record,
    Sleep,
}

#[cfg(not(test))]
#[derive(Clone, Copy)]
enum AllocationStage {
    Record,
    Sleep,
}

#[cfg(test)]
impl Deadlines {
    pub(crate) fn dispatch_due(
        &mut self,
        now: Instant,
        budget: usize,
        mut dispatch: impl FnMut(&mut Self, DueDeadline),
    ) -> usize {
        let revision_cutoff = self.revision_cutoff();
        let mut dispatched = 0;
        while dispatched < budget {
            let Some(due) = self.pop_due(now, revision_cutoff) else {
                break;
            };
            dispatch(self, due);
            dispatched += 1;
        }
        dispatched
    }

    fn fail_next_allocation_for_test(&self, stage: AllocationStage) {
        self.fail_allocation
            .set(Some(stage));
    }

    fn sleep_address_for_test(&self) -> Option<*const Sleep> {
        self.sleep
            .as_deref()
            .map(std::ptr::from_ref)
    }

    fn record_for_test(&self, owner: DeadlineOwner, kind: DeadlineKind) -> Option<&DeadlineRecord> {
        self.records
            .iter()
            .find(|record| record.owner == owner && record.kind == kind)
    }
}

#[cfg(test)]
mod test_support {
    impl super::Deadlines {
        pub(crate) fn len(&self) -> usize {
            self.records
                .len()
        }
    }
}

#[cfg(test)]
mod tests {
    fn next_deadline(deadlines: &super::Deadlines) -> Option<tokio::time::Instant> {
        deadlines
            .earliest_index()
            .map(|index| deadlines.records[index].deadline)
    }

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
        assert!(
            deadlines
                .records
                .is_empty()
        );
        assert_eq!(next_deadline(&deadlines), None);

        deadlines.fail_next_allocation_for_test(AllocationStage::Sleep);
        assert_eq!(
            deadlines.try_register(owner, DeadlineKind::ClientOverlay, order(1), now),
            Err(DeadlineRegistrationError::OutOfMemory)
        );
        assert!(
            deadlines
                .records
                .is_empty()
        );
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
            .try_register(owner, DeadlineKind::ClientStatus, order(7), now + Duration::from_secs(20))
            .expect("initial registration failed");
        let first_record = *deadlines
            .record_for_test(owner, DeadlineKind::ClientStatus)
            .expect("initial record disappeared");
        let sleep = deadlines
            .sleep_address_for_test()
            .expect("initial registration created no sleep");

        deadlines.fail_next_allocation_for_test(AllocationStage::Record);
        let reset = deadlines
            .try_register(owner, DeadlineKind::ClientStatus, order(7), now + Duration::from_secs(5))
            .expect("existing reset consulted the allocation seam");
        let reset_record = deadlines
            .record_for_test(owner, DeadlineKind::ClientStatus)
            .expect("reset removed the record");
        assert_eq!(reset.get(), first.get() + 1);
        assert_eq!(reset_record.dispatch_order, first_record.dispatch_order);
        assert_eq!(deadlines.sleep_address_for_test(), Some(sleep));
        assert_eq!(next_deadline(&deadlines), Some(now + Duration::from_secs(5)));

        let other = DeadlineOwner::Client(client(2));
        assert_eq!(
            deadlines.try_register(other, DeadlineKind::ClientStatus, order(8), now),
            Err(DeadlineRegistrationError::OutOfMemory),
            "reset consumed the pending allocation failure"
        );
        assert_eq!(
            deadlines
                .records
                .len(),
            1
        );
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
                .try_register(target, kind, dispatch_order, now + Duration::from_secs(delay))
                .expect("test deadline registration failed");
        }

        deadlines.fail_next_allocation_for_test(AllocationStage::Record);
        assert!(deadlines.cancel(owner, DeadlineKind::ClientOverlay));
        assert_eq!(deadlines.remove_owner(owner), 1);
        assert_eq!(
            deadlines
                .records
                .len(),
            1
        );
        assert!(
            deadlines
                .record_for_test(survivor, DeadlineKind::ClientMessage)
                .is_some()
        );
        assert_eq!(next_deadline(&deadlines), Some(now + Duration::from_secs(3)));

        assert_eq!(
            deadlines
                .try_register(DeadlineOwner::Client(client(3)), DeadlineKind::ClientMessage, order(1), now,),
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
                .try_register(later, DeadlineKind::ClientMessage, order(2), start + Duration::from_secs(20))
                .unwrap();
            deadlines
                .try_register(earlier, DeadlineKind::ClientMessage, order(1), start + Duration::from_secs(5))
                .unwrap();
        }
        let sleep = deadlines
            .sleep_address_for_test()
            .unwrap();
        assert_eq!(next_deadline(&deadlines), Some(start + Duration::from_secs(5)));
        assert_eq!(poll_ready(&mut deadlines), Poll::Pending);

        assert!(deadlines.cancel(earlier, DeadlineKind::ClientMessage));
        assert_eq!(deadlines.sleep_address_for_test(), Some(sleep));
        assert_eq!(next_deadline(&deadlines), Some(start + Duration::from_secs(20)));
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
        let sleep = deadlines
            .sleep_address_for_test()
            .unwrap();

        assert!(deadlines.cancel(owner, DeadlineKind::Redraw));
        assert!(
            deadlines
                .records
                .is_empty()
        );
        assert_eq!(next_deadline(&deadlines), None);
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
        for (owner, dispatch_order, delay) in
            [(later_first, order(2), 20), (earlier, order(3), 10), (later_second, order(1), 20)]
        {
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
            dispatch_due_turn(&mut deadlines, now + Duration::from_secs(20), 2, |_, due| {
                first_turn.push((
                    due.owner,
                    due.revision
                        .get(),
                ));
            },),
            2
        );
        assert_eq!(first_turn, [(earlier, 2), (later_second, 3)]);
        assert_eq!(
            deadlines
                .records
                .len(),
            1
        );
        assert_eq!(next_deadline(&deadlines), Some(now + Duration::from_secs(20)));

        let mut second_turn = Vec::new();
        assert_eq!(
            dispatch_due_turn(&mut deadlines, now + Duration::from_secs(20), 1, |_, due| {
                second_turn.push(due.owner);
            },),
            1
        );
        assert_eq!(second_turn, [later_first]);
        assert!(
            deadlines
                .records
                .is_empty()
        );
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
        assert_eq!(dispatch_due_turn(&mut deadlines, now, 2, |_, due| dispatched.push(due.owner)), 2);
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
        for (owner, dispatch_order) in [(first, order(1)), (cancelled, order(2)), (survivor, order(3))] {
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
        assert!(
            deadlines
                .records
                .is_empty()
        );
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
        assert_eq!(dispatch_due_turn(&mut deadlines, now, 2, |_, due| second_turn.push(due.owner)), 2);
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
        assert_eq!(
            deadlines
                .records
                .len(),
            1
        );

        let mut second_turn = Vec::new();
        assert_eq!(dispatch_due_turn(&mut deadlines, now, 8, |_, due| second_turn.push(due.kind)), 1);
        assert_eq!(second_turn, [DeadlineKind::Redraw]);
        assert!(
            deadlines
                .records
                .is_empty()
        );
    }
}
