use std::cell::{Cell, RefCell, UnsafeCell};
use std::collections::{TryReserveError, VecDeque};
use std::ffi::c_void;
use std::marker::PhantomData;
use std::num::NonZeroU64;
use std::ptr::NonNull;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use tokio::time::Instant;

use crate::mux::model::{ClientFileKey, ClientKey, FormatJobKey, ModelRegistry, SessionKey};
#[cfg(test)]
use crate::runtime::deadline::DueDeadline;
use crate::runtime::deadline::{
    DeadlineDispatchOrder, DeadlineKind, DeadlineOwner, DeadlineRegistrationError, DeadlineRevision, Deadlines,
    InputDeadlineOwner,
};
use crate::terminal::input::{InputContexts, InputParser};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DeferredFree {
    Client(ClientKey),
    Session(SessionKey),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub(crate) struct StartRequestId(NonZeroU64);

impl StartRequestId {
    pub(crate) const fn get(self) -> u64 {
        self.0
            .get()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FormatStartRequest {
    pub(crate) id: StartRequestId,
    pub(crate) job: FormatJobKey,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PendingEnqueueError {
    IdentifierExhausted,
    ShuttingDown,
    StorageUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FileStreamAllocationError {
    Exhausted,
}

struct TurnQueue<T> {
    entries: VecDeque<T>,
    #[cfg(test)]
    fail_next_push: bool,
}

impl<T> Default for TurnQueue<T> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            #[cfg(test)]
            fail_next_push: false,
        }
    }
}

impl<T> TurnQueue<T> {
    fn try_push(&mut self, entry: T) -> Result<(), TryReserveError> {
        #[cfg(test)]
        if std::mem::take(&mut self.fail_next_push) {
            return Err(allocation_failure_for_test());
        }
        self.entries
            .try_reserve(1)?;
        self.entries
            .push_back(entry);
        Ok(())
    }

    fn turn_cutoff(&self, budget: usize) -> usize {
        self.entries
            .len()
            .min(budget)
    }

    fn pop_before_cutoff(&mut self, remaining: &mut usize) -> Option<T> {
        if *remaining == 0 {
            return None;
        }
        let entry = self
            .entries
            .pop_front()?;
        *remaining -= 1;
        Some(entry)
    }

    fn has_pending(&self) -> bool {
        !self
            .entries
            .is_empty()
    }

    #[cfg(test)]
    fn fail_next_push_for_test(&mut self) {
        self.fail_next_push = true;
    }
}

type DeferredFreeQueue = TurnQueue<DeferredFree>;
type FileDoneQueue = TurnQueue<ClientFileKey>;
type FormatStartQueue = TurnQueue<FormatStartRequest>;

pub(crate) struct CoreState {
    registry: UnsafeCell<ModelRegistry>,
    deadlines: UnsafeCell<Deadlines>,
    input_contexts: UnsafeCell<InputContexts>,
    deferred_free: UnsafeCell<DeferredFreeQueue>,
    file_done: UnsafeCell<FileDoneQueue>,
    format_start: UnsafeCell<FormatStartQueue>,
    pending_work_waker: RefCell<Option<Waker>>,
    next_deadline_order: Cell<u32>,
    next_input_owner: Cell<u64>,
    next_mode_instance: Cell<u64>,
    next_file_stream: Cell<Option<core::ffi::c_int>>,
    next_format_start_request: Cell<Option<StartRequestId>>,
    shutting_down: Cell<bool>,
    role_deadline_orders: [Cell<Option<DeadlineDispatchOrder>>; 3],
}

impl CoreState {
    pub(crate) fn new() -> Self {
        Self {
            registry: UnsafeCell::new(ModelRegistry::new()),
            deadlines: UnsafeCell::new(Deadlines::default()),
            input_contexts: UnsafeCell::new(InputContexts::default()),
            deferred_free: UnsafeCell::new(DeferredFreeQueue::default()),
            file_done: UnsafeCell::new(FileDoneQueue::default()),
            format_start: UnsafeCell::new(FormatStartQueue::default()),
            pending_work_waker: RefCell::new(None),
            next_deadline_order: Cell::new(1),
            next_input_owner: Cell::new(1),
            next_mode_instance: Cell::new(1),
            next_file_stream: Cell::new(Some(3)),
            next_format_start_request: Cell::new(StartRequestId::new(1)),
            shutting_down: Cell::new(false),
            role_deadline_orders: std::array::from_fn(|_| Cell::new(None)),
        }
    }

    pub(crate) fn handle(&self) -> CoreHandle {
        CoreHandle {
            state: NonNull::from(self).cast(),
            not_send_sync: PhantomData,
        }
    }

    pub(super) fn deadlines_mut(&mut self) -> &mut Deadlines {
        self.deadlines
            .get_mut()
    }

    pub(super) fn try_defer_free(&mut self, deferred: DeferredFree) -> Result<(), TryReserveError> {
        self.deferred_free
            .get_mut()
            .try_push(deferred)
    }

    pub(super) fn deferred_free_turn_cutoff(&self, budget: usize) -> usize {
        // Only the role thread accesses this queue, and the borrow ends here.
        unsafe {
            &*self
                .deferred_free
                .get()
        }
        .turn_cutoff(budget)
    }

    pub(super) fn pop_deferred_free(&mut self, remaining: &mut usize) -> Option<DeferredFree> {
        self.deferred_free
            .get_mut()
            .pop_before_cutoff(remaining)
    }

    pub(super) fn file_done_turn_cutoff(&self, budget: usize) -> usize {
        // Only the role thread accesses this queue, and the borrow ends here.
        unsafe {
            &*self
                .file_done
                .get()
        }
        .turn_cutoff(budget)
    }

    pub(super) fn pop_file_done(&mut self, remaining: &mut usize) -> Option<ClientFileKey> {
        self.file_done
            .get_mut()
            .pop_before_cutoff(remaining)
    }

    pub(super) fn format_start_turn_cutoff(&self, budget: usize) -> usize {
        // Only the role thread accesses this queue, and the borrow ends here.
        unsafe {
            &*self
                .format_start
                .get()
        }
        .turn_cutoff(budget)
    }

    pub(super) fn pop_format_start(&mut self, remaining: &mut usize) -> Option<FormatStartRequest> {
        self.format_start
            .get_mut()
            .pop_before_cutoff(remaining)
    }

    pub(super) fn has_file_done(&self) -> bool {
        unsafe {
            &*self
                .file_done
                .get()
        }
        .has_pending()
    }

    pub(super) fn has_format_start(&self) -> bool {
        unsafe {
            &*self
                .format_start
                .get()
        }
        .has_pending()
    }

    pub(super) fn poll_pending_work(&self, context: &mut Context<'_>) -> Poll<()> {
        if self.has_file_done() || self.has_format_start() {
            return Poll::Ready(());
        }
        let mut waker = self
            .pending_work_waker
            .borrow_mut();
        if !waker
            .as_ref()
            .is_some_and(|registered| registered.will_wake(context.waker()))
        {
            *waker = Some(
                context
                    .waker()
                    .clone(),
            );
        }
        Poll::Pending
    }

    fn wake_pending_work(&self) {
        if let Some(waker) = self
            .pending_work_waker
            .borrow_mut()
            .take()
        {
            waker.wake();
        }
    }
}

/// Opaque, non-owning access to the driver-owned core state.
///
/// The pointed-to `CoreState` stays in one stable allocation while its role
/// driver is alive, including while that driver performs orderly shutdown.
/// The marker keeps handles local to the role thread.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(transparent)]
pub(crate) struct CoreHandle {
    state: NonNull<c_void>,
    not_send_sync: PhantomData<Rc<()>>,
}

impl CoreHandle {
    /// Allocate the next role-local file stream in the legacy `[3, i32::MAX]` range.
    /// The originating role must remain alive on the current thread.
    pub(crate) unsafe fn allocate_file_stream(self) -> Result<core::ffi::c_int, FileStreamAllocationError> {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        let stream = state
            .next_file_stream
            .get()
            .ok_or(FileStreamAllocationError::Exhausted)?;
        state
            .next_file_stream
            .set(stream.checked_add(1));
        Ok(stream)
    }

    /// Allocate a mode identity which is never reused within this role.
    /// The originating role must remain alive on the current thread.
    pub(crate) unsafe fn allocate_mode_instance(
        self,
    ) -> Result<crate::runtime::deadline::ModeInstance, DeadlineRegistrationError> {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        let value = state
            .next_mode_instance
            .get();
        let next = value
            .checked_add(1)
            .ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        let instance = crate::runtime::deadline::ModeInstance::new(value)
            .ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        state
            .next_mode_instance
            .set(next);
        Ok(instance)
    }

    /// Return the role owner's persistent rank for one of its three deadlines.
    /// The originating role must remain alive on this thread.
    pub(crate) unsafe fn role_deadline_order(
        self,
        kind: DeadlineKind,
    ) -> Result<DeadlineDispatchOrder, DeadlineRegistrationError> {
        let index = match kind {
            DeadlineKind::ServerTidy => 0,
            DeadlineKind::Redraw => 1,
            DeadlineKind::AlertsDispatch => 2,
            _ => return Err(DeadlineRegistrationError::InvalidOwner),
        };
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        if let Some(order) = state.role_deadline_orders[index].get() {
            return Ok(order);
        }
        let order = unsafe { self.allocate_deadline_order()? };
        state.role_deadline_orders[index].set(Some(order));
        Ok(order)
    }

    /// Allocate a stable tie-break rank, retained by the domain across disarm/rearm.
    /// The role owning this handle must still be alive on the current thread.
    pub(crate) unsafe fn allocate_deadline_order(
        self,
    ) -> Result<DeadlineDispatchOrder, DeadlineRegistrationError> {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        let rank = state
            .next_deadline_order
            .get();
        let next = rank
            .checked_add(1)
            .ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        let order = DeadlineDispatchOrder::new(rank).ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        state
            .next_deadline_order
            .set(next);
        Ok(order)
    }

    /// Registers one live parser and allocates its stable deadline identity.
    /// The parser must be removed before its allocation is freed.
    pub(crate) unsafe fn try_register_input_context(
        self,
        context: NonNull<InputParser>,
    ) -> Result<(InputDeadlineOwner, [DeadlineDispatchOrder; 2]), DeadlineRegistrationError> {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        let value = state
            .next_input_owner
            .get();
        let next = value
            .checked_add(1)
            .ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        let owner = InputDeadlineOwner::new(value).ok_or(DeadlineRegistrationError::RevisionExhausted)?;
        let orders = [unsafe { self.allocate_deadline_order()? }, unsafe { self.allocate_deadline_order()? }];
        unsafe {
            &mut *state
                .input_contexts
                .get()
        }
        .try_register(owner, context)?;
        state
            .next_input_owner
            .set(next);
        Ok((owner, orders))
    }

    /// Resolves a live parser without retaining a registry borrow.
    /// The parser owner must remain live until the returned pointer is used.
    pub(crate) unsafe fn input_context(self, owner: InputDeadlineOwner) -> Option<NonNull<InputParser>> {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        unsafe {
            &*state
                .input_contexts
                .get()
        }
        .context(owner)
    }

    /// Disarms and unregisters a parser before its allocation is freed.
    pub(crate) unsafe fn remove_input_context(self, owner: InputDeadlineOwner) -> bool {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        unsafe {
            &mut *state
                .deadlines
                .get()
        }
        .remove_owner(DeadlineOwner::Input(owner));
        unsafe {
            &mut *state
                .input_contexts
                .get()
        }
        .remove(owner)
    }

    #[cfg(test)]
    pub(crate) unsafe fn input_context_count(self) -> usize {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        unsafe {
            &*state
                .input_contexts
                .get()
        }
        .len()
    }

    #[cfg(test)]
    pub(crate) unsafe fn deadline_count(self) -> usize {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        unsafe {
            &*state
                .deadlines
                .get()
        }
        .len()
    }

    #[cfg(test)]
    pub(crate) unsafe fn pop_due_for_test(self, now: Instant) -> Option<DueDeadline> {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        let deadlines = unsafe {
            &mut *state
                .deadlines
                .get()
        };
        let cutoff = deadlines.revision_cutoff();
        deadlines.pop_due(now, cutoff)
    }

    /// Queue a named final-free operation without retaining a model borrow.
    /// The role must be alive, with no overlapping access to this queue.
    pub(crate) unsafe fn try_defer_free(self, deferred: DeferredFree) -> Result<(), TryReserveError> {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        unsafe {
            &mut *state
                .deferred_free
                .get()
        }
        .try_push(deferred)?;
        state.wake_pending_work();
        Ok(())
    }

    /// Queue exactly one terminal file completion by stable model identity.
    /// The role must be alive, with no overlapping access to this queue.
    pub(crate) unsafe fn try_enqueue_file_done(self, file: ClientFileKey) -> Result<(), PendingEnqueueError> {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        unsafe {
            &mut *state
                .file_done
                .get()
        }
        .try_push(file)
        .map_err(|_| PendingEnqueueError::StorageUnavailable)?;
        state.wake_pending_work();
        Ok(())
    }

    /// Queue one format start with a role-local, monotonic request identity.
    /// The request counter advances only after the queue accepts the entry.
    pub(crate) unsafe fn try_enqueue_format_start(
        self,
        job: FormatJobKey,
    ) -> Result<StartRequestId, PendingEnqueueError> {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        if state
            .shutting_down
            .get()
        {
            return Err(PendingEnqueueError::ShuttingDown);
        }
        let id = state
            .next_format_start_request
            .get()
            .ok_or(PendingEnqueueError::IdentifierExhausted)?;
        unsafe {
            &mut *state
                .format_start
                .get()
        }
        .try_push(FormatStartRequest {
            id,
            job,
        })
        .map_err(|_| PendingEnqueueError::StorageUnavailable)?;
        state
            .next_format_start_request
            .set(
                id.get()
                    .checked_add(1)
                    .and_then(StartRequestId::new),
            );
        state.wake_pending_work();
        Ok(id)
    }

    pub(crate) unsafe fn has_pending_file_done(self) -> bool {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        state.has_file_done()
    }

    pub(crate) unsafe fn has_pending_format_start(self) -> bool {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        state.has_format_start()
    }

    pub(crate) unsafe fn begin_shutdown(self) {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        state
            .shutting_down
            .set(true);
        state.wake_pending_work();
    }

    pub(crate) unsafe fn is_shutting_down(self) -> bool {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        state
            .shutting_down
            .get()
    }

    /// Runs one short, exclusive registry operation.
    ///
    /// # Safety
    ///
    /// The originating role driver must still own the core. Registry access
    /// must not overlap or re-enter this closure. The closure must not invoke
    /// callbacks or destructors which can access the registry, and references
    /// derived from `registry` must not be retained after it returns.
    pub(crate) unsafe fn with_registry<R>(self, use_registry: impl FnOnce(&mut ModelRegistry) -> R) -> R {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        use_registry(unsafe {
            &mut *state
                .registry
                .get()
        })
    }

    /// Arms or resets one deadline immediately.
    ///
    /// # Safety
    ///
    /// The originating role driver must still own the core, and no deadline
    /// table access may overlap this operation.
    pub(crate) unsafe fn try_arm(
        self,
        owner: DeadlineOwner,
        kind: DeadlineKind,
        order: DeadlineDispatchOrder,
        at: Instant,
    ) -> Result<DeadlineRevision, DeadlineRegistrationError> {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        unsafe {
            &mut *state
                .deadlines
                .get()
        }
        .try_register(owner, kind, order, at)
    }

    /// Disarms one deadline immediately.
    ///
    /// # Safety
    ///
    /// The originating role driver must still own the core, and no deadline
    /// table access may overlap this operation.
    pub(crate) unsafe fn disarm(self, owner: DeadlineOwner, kind: DeadlineKind) -> bool {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        unsafe {
            &mut *state
                .deadlines
                .get()
        }
        .cancel(owner, kind)
    }

    /// Removes every deadline for an owner immediately.
    ///
    /// # Safety
    ///
    /// The originating role driver must still own the core, and no deadline
    /// table access may overlap this operation.
    pub(crate) unsafe fn remove_deadline_owner(self, owner: DeadlineOwner) -> usize {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        unsafe {
            &mut *state
                .deadlines
                .get()
        }
        .remove_owner(owner)
    }

    /// Reports whether one deadline is currently armed.
    ///
    /// # Safety
    ///
    /// The originating role driver must still own the core, and no deadline
    /// table mutation may overlap this operation.
    pub(crate) unsafe fn is_armed(self, owner: DeadlineOwner, kind: DeadlineKind) -> bool {
        let state = unsafe {
            self.state
                .cast::<CoreState>()
                .as_ref()
        };
        unsafe {
            &*state
                .deadlines
                .get()
        }
        .is_armed(owner, kind)
    }
}

impl StartRequestId {
    const fn new(raw: u64) -> Option<Self> {
        match NonZeroU64::new(raw) {
            Some(raw) => Some(Self(raw)),
            None => None,
        }
    }
}

#[cfg(test)]
fn allocation_failure_for_test() -> TryReserveError {
    Vec::<u8>::new()
        .try_reserve(usize::MAX)
        .expect_err("capacity overflow must fail")
}

#[cfg(test)]
mod tests {
    use std::mem::{needs_drop, size_of};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::{Context, Wake, Waker};

    use crate::runtime::slots::GenerationalKey;

    use super::*;

    fn client(slot: u32) -> ClientKey {
        ClientKey::from_parts(slot, 1).expect("test client key is nonzero")
    }

    fn session(slot: u32) -> SessionKey {
        SessionKey::from_parts(slot, 1).expect("test session key is nonzero")
    }

    fn file(slot: u32, generation: u32) -> ClientFileKey {
        ClientFileKey::from_parts(slot, generation).expect("test file key is nonzero")
    }

    fn format_job(slot: u32) -> FormatJobKey {
        FormatJobKey::from_parts(slot, 1).expect("test format job key is nonzero")
    }

    fn order(rank: u32) -> DeadlineDispatchOrder {
        DeadlineDispatchOrder::new(rank).expect("test dispatch rank is nonzero")
    }

    #[test]
    fn handle_is_copy_non_owning_and_stable_when_core_box_moves() {
        assert_eq!(size_of::<CoreHandle>(), size_of::<*mut c_void>());
        assert!(!needs_drop::<CoreHandle>());

        let owner = Box::new(CoreState::new());
        let handle = owner.handle();
        let before = unsafe { handle.with_registry(|registry| registry as *mut ModelRegistry) };
        let moved_owner = owner;
        let after = unsafe { handle.with_registry(|registry| registry as *mut ModelRegistry) };

        assert_eq!(before, after);
        assert_eq!(handle, moved_owner.handle());
    }

    #[test]
    fn handle_removes_owner_deadlines_immediately() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = Box::new(CoreState::new());
        let handle = owner.handle();
        let deadline_owner = DeadlineOwner::Client(client(1));
        let now = Instant::now();

        unsafe {
            handle
                .try_arm(deadline_owner, DeadlineKind::ClientStatus, order(1), now)
                .unwrap();
            handle
                .try_arm(deadline_owner, DeadlineKind::ClientMessage, order(2), now)
                .unwrap();
            assert!(handle.is_armed(deadline_owner, DeadlineKind::ClientStatus));
            assert!(handle.disarm(deadline_owner, DeadlineKind::ClientStatus));
            assert!(!handle.is_armed(deadline_owner, DeadlineKind::ClientStatus));
            assert_eq!(handle.remove_deadline_owner(deadline_owner), 1);
            assert!(!handle.is_armed(deadline_owner, DeadlineKind::ClientMessage));
        }
    }

    #[test]
    fn role_deadline_order_survives_disarm_and_is_not_shared() {
        let runtime = crate::runtime::build_current_thread().unwrap();
        let _entered = runtime.enter();
        let owner = Box::new(CoreState::new());
        let handle = owner.handle();
        unsafe {
            let redraw = handle
                .role_deadline_order(DeadlineKind::Redraw)
                .unwrap();
            handle
                .try_arm(DeadlineOwner::Role, DeadlineKind::Redraw, redraw, Instant::now())
                .unwrap();
            assert!(handle.disarm(DeadlineOwner::Role, DeadlineKind::Redraw));
            assert_eq!(handle.role_deadline_order(DeadlineKind::Redraw), Ok(redraw));
            assert_ne!(
                handle
                    .allocate_deadline_order()
                    .unwrap(),
                redraw
            );
            assert_eq!(
                handle.role_deadline_order(DeadlineKind::WindowName),
                Err(DeadlineRegistrationError::InvalidOwner)
            );
        }
    }

    #[test]
    fn late_shutdown_handle_has_no_owner_drop_work() {
        let handle = {
            let owner = Box::new(CoreState::new());
            owner.handle()
        };

        assert!(!needs_drop::<CoreHandle>());
        let _late_handle = handle;
    }

    #[test]
    fn deferred_free_cutoff_is_bounded_and_defers_new_entries() {
        let mut core = CoreState::new();
        core.try_defer_free(DeferredFree::Client(client(1)))
            .unwrap();
        core.try_defer_free(DeferredFree::Session(session(1)))
            .unwrap();

        let mut cutoff = core.deferred_free_turn_cutoff(1);
        assert_eq!(core.pop_deferred_free(&mut cutoff), Some(DeferredFree::Client(client(1))));
        core.try_defer_free(DeferredFree::Client(client(2)))
            .unwrap();
        assert_eq!(core.pop_deferred_free(&mut cutoff), None);

        let mut next_cutoff = core.deferred_free_turn_cutoff(64);
        assert_eq!(core.pop_deferred_free(&mut next_cutoff), Some(DeferredFree::Session(session(1))));
        assert_eq!(core.pop_deferred_free(&mut next_cutoff), Some(DeferredFree::Client(client(2))));
        assert_eq!(core.pop_deferred_free(&mut next_cutoff), None);
    }

    #[test]
    fn pending_queues_are_fifo_bounded_and_defer_reentrant_entries() {
        let mut core = CoreState::new();
        let handle = core.handle();
        unsafe {
            handle
                .try_enqueue_file_done(file(1, 1))
                .unwrap();
            handle
                .try_enqueue_file_done(file(2, 1))
                .unwrap();
        }

        let mut cutoff = core.file_done_turn_cutoff(1);
        assert_eq!(core.pop_file_done(&mut cutoff), Some(file(1, 1)));
        unsafe {
            handle
                .try_enqueue_file_done(file(1, 2))
                .unwrap()
        };
        assert_eq!(core.pop_file_done(&mut cutoff), None);

        let mut next_cutoff = core.file_done_turn_cutoff(64);
        assert_eq!(core.pop_file_done(&mut next_cutoff), Some(file(2, 1)));
        assert_eq!(core.pop_file_done(&mut next_cutoff), Some(file(1, 2)));
        assert_eq!(core.pop_file_done(&mut next_cutoff), None);
    }

    #[test]
    fn stale_pending_key_consumes_the_snapshotted_budget() {
        let mut core = CoreState::new();
        let handle = core.handle();
        let stale = file(1, 1);
        let replacement = file(1, 2);
        unsafe {
            handle
                .try_enqueue_file_done(stale)
                .unwrap()
        };

        let mut cutoff = core.file_done_turn_cutoff(1);
        assert_eq!(core.pop_file_done(&mut cutoff), Some(stale));
        unsafe {
            handle
                .try_enqueue_file_done(replacement)
                .unwrap()
        };
        assert_eq!(core.pop_file_done(&mut cutoff), None);
        assert!(core.has_file_done());
    }

    #[test]
    fn cross_queue_reentry_waits_when_both_cutoffs_were_frozen_at_turn_start() {
        let mut core = CoreState::new();
        let handle = core.handle();
        unsafe {
            handle
                .try_enqueue_format_start(format_job(1))
                .unwrap()
        };

        let mut format_remaining = core.format_start_turn_cutoff(64);
        let mut file_remaining = core.file_done_turn_cutoff(64);
        assert!(
            core.pop_format_start(&mut format_remaining)
                .is_some()
        );
        unsafe {
            handle
                .try_enqueue_file_done(file(1, 1))
                .unwrap()
        };

        assert_eq!(core.pop_file_done(&mut file_remaining), None);
        let mut next_file_remaining = core.file_done_turn_cutoff(64);
        assert_eq!(core.pop_file_done(&mut next_file_remaining), Some(file(1, 1)));
    }

    #[test]
    fn role_local_allocators_are_independent_and_preserve_identity() {
        let mut first = CoreState::new();
        let mut second = CoreState::new();
        let first_handle = first.handle();
        let second_handle = second.handle();

        unsafe {
            assert_eq!(first_handle.allocate_file_stream(), Ok(3));
            assert_eq!(first_handle.allocate_file_stream(), Ok(4));
            assert_eq!(second_handle.allocate_file_stream(), Ok(3));
            assert_eq!(
                first_handle.try_enqueue_format_start(format_job(1)),
                Ok(StartRequestId::new(1).unwrap())
            );
            assert_eq!(
                first_handle.try_enqueue_format_start(format_job(2)),
                Ok(StartRequestId::new(2).unwrap())
            );
            assert_eq!(
                second_handle.try_enqueue_format_start(format_job(1)),
                Ok(StartRequestId::new(1).unwrap())
            );
        }

        let mut first_cutoff = first.format_start_turn_cutoff(64);
        assert_eq!(
            first.pop_format_start(&mut first_cutoff),
            Some(FormatStartRequest {
                id: StartRequestId::new(1).unwrap(),
                job: format_job(1),
            })
        );
        assert_eq!(
            first.pop_format_start(&mut first_cutoff),
            Some(FormatStartRequest {
                id: StartRequestId::new(2).unwrap(),
                job: format_job(2),
            })
        );
        let mut second_cutoff = second.format_start_turn_cutoff(64);
        assert_eq!(
            second.pop_format_start(&mut second_cutoff),
            Some(FormatStartRequest {
                id: StartRequestId::new(1).unwrap(),
                job: format_job(1),
            })
        );
    }

    #[test]
    fn stream_allocation_uses_the_last_positive_c_int_then_exhausts() {
        let core = CoreState::new();
        core.next_file_stream
            .set(Some(core::ffi::c_int::MAX));
        let handle = core.handle();

        unsafe {
            assert_eq!(handle.allocate_file_stream(), Ok(core::ffi::c_int::MAX));
            assert_eq!(handle.allocate_file_stream(), Err(FileStreamAllocationError::Exhausted));
        }
    }

    #[test]
    fn failed_enqueue_commits_neither_work_nor_request_identity() {
        let mut core = CoreState::new();
        let handle = core.handle();
        core.file_done
            .get_mut()
            .fail_next_push_for_test();
        assert_eq!(
            unsafe { handle.try_enqueue_file_done(file(1, 1)) },
            Err(PendingEnqueueError::StorageUnavailable)
        );
        assert!(!core.has_file_done());

        core.format_start
            .get_mut()
            .fail_next_push_for_test();
        assert_eq!(
            unsafe { handle.try_enqueue_format_start(format_job(1)) },
            Err(PendingEnqueueError::StorageUnavailable)
        );
        assert!(!core.has_format_start());
        assert_eq!(
            unsafe { handle.try_enqueue_format_start(format_job(1)) },
            Ok(StartRequestId::new(1).unwrap())
        );
    }

    struct WakeFlag(AtomicBool);

    impl Wake for WakeFlag {
        fn wake(self: Arc<Self>) {
            self.0
                .store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn successful_pending_enqueue_wakes_a_registered_driver_wait() {
        let core = CoreState::new();
        let handle = core.handle();
        let flag = Arc::new(WakeFlag(AtomicBool::new(false)));
        let waker = Waker::from(flag.clone());
        let mut context = Context::from_waker(&waker);
        assert_eq!(core.poll_pending_work(&mut context), Poll::Pending);

        unsafe {
            handle
                .try_enqueue_file_done(file(1, 1))
                .unwrap()
        };
        assert!(
            flag.0
                .load(Ordering::SeqCst)
        );
        assert_eq!(core.poll_pending_work(&mut context), Poll::Ready(()));
    }
}
