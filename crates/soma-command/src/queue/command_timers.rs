//! Timer completion is published only by role dispatch, never by comparing the clock in a future.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll, Waker};
use std::time::Instant;

use soma_slots::slot_map::SlotMap;
use soma_timer::deadlines::{DeadlineDispatchOrder, DispatchOrders, TimerKind};
use soma_timer::timer_table::{TimerTable, Timers};

soma_slots::key_type! {
    /// Non-owning identity issued only by the command timer store.
    pub struct CommandTimerKey;
}

/// The completion signal for an async command's delay.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CommandTimer {
    /// Wakes the future waiting on this dispatched timer record.
    Wake,
}

impl TimerKind for CommandTimer {
    type Owner = CommandTimerKey;

    fn belongs_to(self, _: CommandTimerKey) -> bool {
        true
    }
}

/// The wait owns this signal; records do not extend its lifetime.
struct TimerSlot {
    fired: Cell<bool>,
    waker: RefCell<Option<Waker>>,
}

/// Role-owned records with weak completion slots, so abandoning a wait needs no role re-entry.
#[derive(Default)]
pub struct CommandTimers {
    table: TimerTable<CommandTimer>,
    slots: RefCell<SlotMap<CommandTimerKey, Weak<TimerSlot>>>,
}

impl CommandTimers {
    /// Borrows the role's shared dispatch order and sampled turn time.
    pub(crate) fn view<'a>(&'a self, orders: &'a DispatchOrders, now: Instant) -> CommandTimerView<'a> {
        CommandTimerView {
            store: self,
            timers: Timers::new(&self.table, orders, now),
        }
    }
}

/// Command timer operations paired with the role's shared dispatch order and sampled time.
#[derive(Clone, Copy)]
pub struct CommandTimerView<'a> {
    store: &'a CommandTimers,
    timers: Timers<'a, CommandTimer>,
}

impl<'a> CommandTimerView<'a> {
    /// Allocates a role-wide rank for ordering simultaneous deadlines.
    pub fn new_order(self) -> DeadlineDispatchOrder {
        self.timers
            .new_order()
    }

    /// Returns the sampled turn time, not a freshly read clock.
    pub fn now(self) -> Instant {
        self.timers
            .now()
    }

    /// Registers a completion that remains pending even for an already due deadline until dispatched.
    pub fn sleep(self, order: DeadlineDispatchOrder, at: Instant) -> TimerWait {
        // The wait owns the signal; the role table keeps only a weak reference for dispatch.
        let slot = Rc::new(TimerSlot {
            fired: Cell::new(false),
            waker: RefCell::default(),
        });
        let owner = self
            .store
            .slots
            .borrow_mut()
            .insert(Rc::downgrade(&slot));
        self.timers
            .arm(owner, CommandTimer::Wake, order, at);
        TimerWait {
            slot,
        }
    }

    /// Publishes one dispatched record; an abandoned wait is harmless.
    pub fn fire(self, owner: CommandTimerKey) {
        let slot = self
            .store
            .slots
            .borrow_mut()
            .remove(owner);
        let Some(slot) = slot.and_then(|slot| slot.upgrade()) else {
            return;
        };
        slot.fired
            .set(true);
        let waker = slot
            .waker
            .borrow_mut()
            .take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Lends this family's records to the role's timer merge.
    pub fn table(self) -> &'a TimerTable<CommandTimer> {
        self.timers
            .table()
    }
}

/// An owned timer completion; dropping it leaves its weak record to be dispatched and ignored.
pub struct TimerWait {
    slot: Rc<TimerSlot>,
}

impl Future for TimerWait {
    type Output = ();

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<()> {
        if self
            .slot
            .fired
            .get()
        {
            return Poll::Ready(());
        }
        *self
            .slot
            .waker
            .borrow_mut() = Some(
            context
                .waker()
                .clone(),
        );
        Poll::Pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures;

    #[test]
    fn due_wait_stays_pending_until_its_record_is_dispatched() {
        let core = test_fixtures::test_core();
        let timers = core
            .command_borrow()
            .command_timers();
        let mut wait = timers.sleep(timers.new_order(), timers.now());
        let mut context = Context::from_waker(Waker::noop());
        assert!(
            Pin::new(&mut wait)
                .poll(&mut context)
                .is_pending()
        );
        let table = timers
            .table()
            .records();
        let cutoff = table
            .borrow()
            .revision_cutoff();
        let due = table
            .borrow_mut()
            .pop_due(timers.now(), cutoff)
            .unwrap();
        assert!(
            Pin::new(&mut wait)
                .poll(&mut context)
                .is_pending(),
            "popping is not dispatch"
        );
        timers.fire(due.owner);
        assert!(
            Pin::new(&mut wait)
                .poll(&mut context)
                .is_ready()
        );
    }

    #[test]
    fn abandoned_wait_record_is_dispatched_harmlessly() {
        let core = test_fixtures::test_core();
        let timers = core
            .command_borrow()
            .command_timers();
        let wait = timers.sleep(timers.new_order(), timers.now());
        drop(wait);
        let table = timers
            .table()
            .records();
        let cutoff = table
            .borrow()
            .revision_cutoff();
        let due = table
            .borrow_mut()
            .pop_due(timers.now(), cutoff)
            .unwrap();
        timers.fire(due.owner);
        timers.fire(due.owner);
        assert!(
            core.command_borrow()
                .command_state()
                .timers()
                .slots
                .borrow()
                .is_empty()
        );
    }
}
