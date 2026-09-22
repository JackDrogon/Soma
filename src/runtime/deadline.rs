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
                | (
                    DisplayPanes | WindowClock | CopyDrag | CopyRefresh,
                    UiMode { .. }
                )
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

    pub(crate) const fn get(self) -> u32 {
        self.0.get()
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
    // The domain owner retains the old EventToken slot rank and supplies it on
    // every arm, so disarm/rearm does not invent a new equal-deadline order.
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
        let sleep = if self.sleep.is_none() {
            Some(self.allocate_sleep(deadline)?)
        } else {
            None
        };

        if let Some(sleep) = sleep {
            self.sleep = Some(sleep);
        }
        self.records.push(DeadlineRecord {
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
        self.records.swap_remove(index);
        self.reset_sleep_to_earliest();
        true
    }

    pub(crate) fn remove_owner(&mut self, owner: DeadlineOwner) -> usize {
        let before = self.records.len();
        let mut index = 0;
        while index < self.records.len() {
            if self.records[index].owner == owner {
                self.records.swap_remove(index);
            } else {
                index += 1;
            }
        }
        let removed = before - self.records.len();
        if removed != 0 {
            self.reset_sleep_to_earliest();
        }
        removed
    }

    pub(crate) fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
        if self.records.is_empty() {
            return Poll::Pending;
        }
        let Some(sleep) = self.sleep.as_mut() else {
            return Poll::Pending;
        };
        Future::poll(sleep.as_mut(), cx)
    }

    pub(crate) fn revision_cutoff(&self) -> DeadlineRevision {
        DeadlineRevision(self.last_revision)
    }

    pub(crate) fn pop_due(
        &mut self,
        now: Instant,
        revision_cutoff: DeadlineRevision,
    ) -> Option<DueDeadline> {
        let index = self.earliest_due_index(now, revision_cutoff)?;
        let record = self.records.swap_remove(index);
        self.reset_sleep_to_earliest();
        Some(DueDeadline {
            owner: record.owner,
            kind: record.kind,
            revision: record.revision,
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.records.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub(crate) fn is_armed(&self, owner: DeadlineOwner, kind: DeadlineKind) -> bool {
        self.records
            .iter()
            .any(|record| record.owner == owner && record.kind == kind)
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.earliest_index()
            .map(|index| self.records[index].deadline)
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

    fn allocate_sleep(
        &self,
        deadline: Instant,
    ) -> Result<Pin<Box<Sleep>>, DeadlineRegistrationError> {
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
        if self.fail_allocation.get() == Some(stage) {
            self.fail_allocation.set(None);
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
        self.fail_allocation.set(Some(stage));
    }

    fn sleep_address_for_test(&self) -> Option<*const Sleep> {
        self.sleep.as_deref().map(std::ptr::from_ref)
    }

    fn record_for_test(&self, owner: DeadlineOwner, kind: DeadlineKind) -> Option<&DeadlineRecord> {
        self.records
            .iter()
            .find(|record| record.owner == owner && record.kind == kind)
    }
}

#[cfg(test)]
#[path = "deadline_tests.rs"]
mod tests;
