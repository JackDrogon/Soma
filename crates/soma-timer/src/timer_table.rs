use std::cell::RefCell;
use std::time::Instant;

use crate::deadlines::{DeadlineDispatchOrder, DeadlineRevision, Deadlines, DispatchOrders, TimerKind};

/// One family's table together with the role's shared rank issuer and the turn's sampled time: what an owner
/// needs to arm its timers without reading the clock itself.
pub struct Timers<'a, K: TimerKind> {
    table: &'a TimerTable<K>,
    orders: &'a DispatchOrders,
    now: Instant,
}

impl<K: TimerKind> Clone for Timers<'_, K> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<K: TimerKind> Copy for Timers<'_, K> {}

impl<'a, K: TimerKind> Timers<'a, K> {
    /// Pairs a family's table with the role's rank issuer and the time `now` the caller sampled for this turn.
    pub fn new(table: &'a TimerTable<K>, orders: &'a DispatchOrders, now: Instant) -> Self {
        Self {
            table,
            orders,
            now,
        }
    }

    /// The family's table.
    pub fn table(self) -> &'a TimerTable<K> {
        self.table
    }

    /// The time sampled when the role woke for this turn; owners compute due times from it, as tmux's timers
    /// use libevent's cached time.
    pub fn now(self) -> Instant {
        self.now
    }

    /// Allocates a rank from the role-wide sequence, so ties order the same across tables.
    pub fn new_order(self) -> DeadlineDispatchOrder {
        self.orders
            .next()
    }

    /// See [`TimerTable::records`].
    pub fn records(self) -> &'a RefCell<Deadlines<K>> {
        self.table
            .records()
    }

    /// See [`TimerTable::arm`].
    pub fn arm(self, owner: K::Owner, kind: K, order: DeadlineDispatchOrder, at: Instant) -> DeadlineRevision {
        self.table
            .arm(owner, kind, order, at)
    }

    /// See [`TimerTable::disarm`].
    pub fn disarm(self, owner: K::Owner, kind: K) -> bool {
        self.table
            .disarm(owner, kind)
    }

    /// See [`TimerTable::transfer`].
    pub fn transfer(self, from: K::Owner, to: K::Owner, kind: K) -> bool {
        self.table
            .transfer(from, to, kind)
    }

    /// See [`TimerTable::remove_owner`].
    pub fn remove_owner(self, owner: K::Owner) -> usize {
        self.table
            .remove_owner(owner)
    }

    /// See [`TimerTable::is_armed`].
    pub fn is_armed(self, owner: K::Owner, kind: K) -> bool {
        self.table
            .is_armed(owner, kind)
    }
}

/// One owner family's timer records behind a cell, so table operations can run from shared borrows.
/// Each operation borrows the records only for its own duration, never across a callback or owner destruction;
/// the driver lends the cell itself to pop due records.
pub struct TimerTable<K: TimerKind> {
    records: RefCell<Deadlines<K>>,
}

impl<K: TimerKind> Default for TimerTable<K> {
    fn default() -> Self {
        Self {
            records: RefCell::new(Deadlines::default()),
        }
    }
}

impl<K: TimerKind> TimerTable<K> {
    /// Lends the cell without a guard so dispatch and owner teardown may rearm or disarm.
    pub fn records(&self) -> &RefCell<Deadlines<K>> {
        &self.records
    }

    /// Arms or resets one deadline immediately, releasing the table borrow before returning.
    pub fn arm(&self, owner: K::Owner, kind: K, order: DeadlineDispatchOrder, at: Instant) -> DeadlineRevision {
        self.records
            .borrow_mut()
            .register(owner, kind, order, at)
    }

    /// Disarms one deadline immediately, returning whether it was armed.
    pub fn disarm(&self, owner: K::Owner, kind: K) -> bool {
        self.records
            .borrow_mut()
            .cancel(owner, kind)
    }

    /// Hands one armed deadline to a new owner identity unchanged, returning whether it was armed.
    pub fn transfer(&self, from: K::Owner, to: K::Owner, kind: K) -> bool {
        self.records
            .borrow_mut()
            .transfer(from, to, kind)
    }

    /// Removes every deadline of a retiring owner immediately, returning the number removed.
    pub fn remove_owner(&self, owner: K::Owner) -> usize {
        self.records
            .borrow_mut()
            .remove_owner(owner)
    }

    /// Reports whether one owner/kind deadline is armed, borrowing the table only for the query.
    pub fn is_armed(&self, owner: K::Owner, kind: K) -> bool {
        self.records
            .borrow()
            .is_armed(owner, kind)
    }
}
