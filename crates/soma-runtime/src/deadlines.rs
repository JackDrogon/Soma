use std::fmt::Debug;
use std::future::Future;
use std::num::NonZeroU64;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::time::{Instant, Sleep, sleep_until};

/// Nonzero owner-assigned rank used to order records with identical due times.
/// Owners supply their stable rank on every arm; vector position does not define this order.
///
/// # Examples
///
/// ```
/// use soma_runtime::deadlines::DeadlineDispatchOrder;
///
/// let first = DeadlineDispatchOrder::new(1).unwrap();
/// let second = DeadlineDispatchOrder::new(2).unwrap();
/// assert!(first < second);
/// ```
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(transparent)]
pub struct DeadlineDispatchOrder(NonZeroU64);

impl DeadlineDispatchOrder {
    /// Validate a dispatch rank, rejecting zero rather than assigning an implicit order.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_runtime::deadlines::DeadlineDispatchOrder;
    ///
    /// assert!(DeadlineDispatchOrder::new(0).is_none());
    /// assert!(DeadlineDispatchOrder::new(7).is_some());
    /// ```
    pub const fn new(rank: u64) -> Option<Self> {
        match NonZeroU64::new(rank) {
            Some(rank) => Some(Self(rank)),
            None => None,
        }
    }
}

/// An operation to dispatch when an owner's timer expires.
/// The table stores kinds and owner identities, not callbacks or owning references.
///
/// # Examples
///
/// Each kind names the owners it may be armed for:
///
/// ```
/// use soma_runtime::deadlines::TimerKind;
///
/// #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// enum Owner {
///     Reader(u32),
///     Writer(u32),
/// }
///
/// #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// enum Kind {
///     ReadIdle,
///     WriteFlush,
/// }
///
/// impl TimerKind for Kind {
///     type Owner = Owner;
///
///     fn belongs_to(self, owner: Owner) -> bool {
///         matches!(
///             (self, owner),
///             (Kind::ReadIdle, Owner::Reader(_)) | (Kind::WriteFlush, Owner::Writer(_))
///         )
///     }
/// }
///
/// assert!(Kind::ReadIdle.belongs_to(Owner::Reader(1)));
/// assert!(!Kind::ReadIdle.belongs_to(Owner::Writer(1)));
/// ```
pub trait TimerKind: Copy + Eq + Debug {
    /// Non-owning identity used to route a due timer to its owner.
    type Owner: Copy + Eq + Debug;

    /// The pairing rule checked when registering or transferring a timer to an owner.
    ///
    /// # Examples
    ///
    /// Arming a kind for an owner it does not belong to is a programming error:
    ///
    /// ```should_panic
    /// use soma_runtime::deadlines::{DeadlineDispatchOrder, Deadlines, TimerKind};
    /// use tokio::time::Instant;
    ///
    /// #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// struct Owner(u32);
    ///
    /// #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// struct EvenOnly;
    ///
    /// impl TimerKind for EvenOnly {
    ///     type Owner = Owner;
    ///
    ///     fn belongs_to(self, owner: Owner) -> bool {
    ///         owner.0 % 2 == 0
    ///     }
    /// }
    ///
    /// let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// let _entered = runtime.enter();
    /// let mut deadlines = Deadlines::default();
    /// let rank = DeadlineDispatchOrder::new(1).unwrap();
    /// deadlines.register(Owner(3), EvenOnly, rank, Instant::now());
    /// ```
    fn belongs_to(self, owner: Self::Owner) -> bool;
}

/// Registration sequence within one deadline table, incremented on every arm or reset.
/// A turn's cutoff excludes deadlines rearmed during that turn, even if already due.
///
/// # Examples
///
/// ```
/// # use soma_runtime::deadlines::DeadlineDispatchOrder;
/// # use soma_runtime::deadlines::Deadlines;
/// # use soma_runtime::deadlines::TimerKind;
/// # use tokio::time::Instant;
/// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// # struct Owner(u32);
/// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// # enum Kind { Blink }
/// # impl TimerKind for Kind {
/// #     type Owner = Owner;
/// #     fn belongs_to(self, _: Owner) -> bool { true }
/// # }
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _entered = runtime.enter();
/// # let rank = DeadlineDispatchOrder::new(1).unwrap();
/// let mut deadlines = Deadlines::default();
/// let first = deadlines.register(Owner(1), Kind::Blink, rank, Instant::now());
/// // Resetting the same pair is a new arm with a later revision.
/// let reset = deadlines.register(Owner(1), Kind::Blink, rank, Instant::now());
/// assert!(first < reset);
/// assert_eq!(deadlines.revision_cutoff(), reset);
/// ```
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct DeadlineRevision(u64);

impl DeadlineRevision {
    /// Table-local arm sequence used to freeze a turn's cutoff; zero precedes the first registration.
    pub(crate) const fn get(self) -> u64 {
        self.0
    }
}

/// A removed, due record handed to the caller for synchronous domain dispatch.
/// The revision identifies the arm that fired; this value does not keep its owner alive.
///
/// # Examples
///
/// ```
/// # use soma_runtime::deadlines::DeadlineDispatchOrder;
/// # use soma_runtime::deadlines::Deadlines;
/// # use soma_runtime::deadlines::TimerKind;
/// # use tokio::time::Instant;
/// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// # struct Owner(u32);
/// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// # enum Kind { Blink }
/// # impl TimerKind for Kind {
/// #     type Owner = Owner;
/// #     fn belongs_to(self, _: Owner) -> bool { true }
/// # }
/// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
/// # let _entered = runtime.enter();
/// # let rank = DeadlineDispatchOrder::new(1).unwrap();
/// let mut deadlines = Deadlines::default();
/// let now = Instant::now();
/// let revision = deadlines.register(Owner(4), Kind::Blink, rank, now);
///
/// let due = deadlines
///     .pop_due(now, deadlines.revision_cutoff())
///     .unwrap();
/// assert_eq!((due.owner, due.kind, due.revision), (Owner(4), Kind::Blink, revision));
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DueDeadline<K: TimerKind> {
    /// Non-owning identity to which the caller routes this expired timer.
    pub owner: K::Owner,
    /// Operation selected when the timer was armed, for the caller to dispatch synchronously.
    pub kind: K,
    /// Arm or reset sequence that produced this expiry, unchanged by an owner transfer.
    pub revision: DeadlineRevision,
}

/// One armed owner/kind pair, with its current due time, revision, and equal-time rank.
/// Reset replaces this record in place rather than retaining stale arms.
#[derive(Clone, Copy, Debug)]
struct DeadlineRecord<K: TimerKind> {
    deadline: Instant,
    owner: K::Owner,
    revision: DeadlineRevision,
    kind: K,
    // The domain owner retains its own stable rank and supplies it on every
    // arm, so disarm/rearm does not invent a new equal-deadline order.
    dispatch_order: DeadlineDispatchOrder,
}

/// Owned deadline records and one reusable Tokio sleep for the role's synchronous timers.
///
/// There is at most one record per owner/kind pair. An empty table retains its allocated
/// sleep but never polls it; domain owners, not this table, control lifetime and rearming.
///
/// # Examples
///
/// One dispatch turn pops what is due, in due-time then rank order, and leaves rearms for the next turn:
///
/// ```
/// use soma_runtime::deadlines::{DeadlineDispatchOrder, Deadlines, TimerKind};
/// use tokio::time::Instant;
///
/// #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// struct Owner(u32);
///
/// #[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// enum Kind {
///     Blink,
/// }
///
/// impl TimerKind for Kind {
///     type Owner = Owner;
///
///     fn belongs_to(self, _owner: Owner) -> bool {
///         true
///     }
/// }
///
/// let runtime = soma_runtime::runtime_startup::build_current_thread()?;
/// // Arming needs the runtime's timer driver.
/// let _entered = runtime.enter();
///
/// let mut deadlines = Deadlines::default();
/// let now = Instant::now();
/// deadlines.register(Owner(1), Kind::Blink, DeadlineDispatchOrder::new(2).unwrap(), now);
/// deadlines.register(Owner(2), Kind::Blink, DeadlineDispatchOrder::new(1).unwrap(), now);
///
/// let cutoff = deadlines.revision_cutoff();
/// let mut fired = Vec::new();
/// while let Some(due) = deadlines.pop_due(now, cutoff) {
///     fired.push(due.owner);
///     // A rearm during dispatch is newer than the cutoff, so this loop does not see it again.
///     deadlines.register(due.owner, due.kind, DeadlineDispatchOrder::new(3).unwrap(), now);
/// }
/// assert_eq!(fired, [Owner(2), Owner(1)]);
/// assert!(deadlines.is_armed(Owner(1), Kind::Blink));
/// # Ok::<(), std::io::Error>(())
/// ```
pub struct Deadlines<K: TimerKind> {
    records: Vec<DeadlineRecord<K>>,
    sleep: Option<Pin<Box<Sleep>>>,
    last_revision: u64,
}

impl<K: TimerKind> Default for Deadlines<K> {
    fn default() -> Self {
        Self {
            records: Vec::new(),
            sleep: None,
            last_revision: 0,
        }
    }
}

impl<K: TimerKind> Deadlines<K> {
    /// Arms or resets the `kind` deadline of `owner`. Every caller names a fixed kind for its own owner type, so
    /// a mismatch is a programming error; revisions are a u64 sequence that cannot run out.
    ///
    /// Replaces an existing record without growing the table, assigns a new revision, and
    /// retargets the shared sleep. The first arm needs an entered Tokio timer runtime;
    /// new records use ordinary allocation rather than a recoverable allocation result.
    ///
    /// # Panics
    /// Panics when `kind` does not belong to `owner`, or when the first arm happens outside a Tokio runtime.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_runtime::deadlines::DeadlineDispatchOrder;
    /// # use soma_runtime::deadlines::Deadlines;
    /// # use soma_runtime::deadlines::TimerKind;
    /// # use std::time::Duration;
    /// # use tokio::time::Instant;
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # struct Owner(u32);
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # enum Kind { Blink }
    /// # impl TimerKind for Kind {
    /// #     type Owner = Owner;
    /// #     fn belongs_to(self, _: Owner) -> bool { true }
    /// # }
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _entered = runtime.enter();
    /// # let rank = DeadlineDispatchOrder::new(1).unwrap();
    /// let mut deadlines = Deadlines::default();
    /// let now = Instant::now();
    /// deadlines.register(Owner(1), Kind::Blink, rank, now + Duration::from_secs(60));
    /// // Resetting moves the one record for this pair; it does not add a second.
    /// deadlines.register(Owner(1), Kind::Blink, rank, now);
    /// let cutoff = deadlines.revision_cutoff();
    /// assert!(
    ///     deadlines
    ///         .pop_due(now, cutoff)
    ///         .is_some()
    /// );
    /// assert!(
    ///     deadlines
    ///         .pop_due(now, cutoff)
    ///         .is_none()
    /// );
    /// ```
    pub fn register(
        &mut self,
        owner: K::Owner,
        kind: K,
        dispatch_order: DeadlineDispatchOrder,
        deadline: Instant,
    ) -> DeadlineRevision {
        assert!(kind.belongs_to(owner), "{kind:?} is not a deadline of {owner:?}");

        let revision = DeadlineRevision(self.last_revision + 1);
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
            return revision;
        }

        if self
            .sleep
            .is_none()
        {
            self.sleep = Some(Box::pin(sleep_until(deadline)));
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
        revision
    }

    /// Remove one armed owner/kind pair immediately and retarget the sleep.
    /// Returns false when no such record exists; already popped due values are unaffected.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_runtime::deadlines::DeadlineDispatchOrder;
    /// # use soma_runtime::deadlines::Deadlines;
    /// # use soma_runtime::deadlines::TimerKind;
    /// # use tokio::time::Instant;
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # struct Owner(u32);
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # enum Kind { Blink }
    /// # impl TimerKind for Kind {
    /// #     type Owner = Owner;
    /// #     fn belongs_to(self, _: Owner) -> bool { true }
    /// # }
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _entered = runtime.enter();
    /// # let rank = DeadlineDispatchOrder::new(1).unwrap();
    /// let mut deadlines = Deadlines::default();
    /// deadlines.register(Owner(1), Kind::Blink, rank, Instant::now());
    /// assert!(deadlines.cancel(Owner(1), Kind::Blink));
    /// assert!(!deadlines.cancel(Owner(1), Kind::Blink));
    /// assert!(!deadlines.is_armed(Owner(1), Kind::Blink));
    /// ```
    pub fn cancel(&mut self, owner: K::Owner, kind: K) -> bool {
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

    /// Hand one armed record to another owner of the same type, keeping its due time, revision and rank.
    /// Used when an owner's identity changes but its running timer must not (a terminal's new transport epoch).
    /// Returns false when `from` has no such record.
    ///
    /// # Panics
    /// Panics when `kind` does not belong to `to`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_runtime::deadlines::DeadlineDispatchOrder;
    /// # use soma_runtime::deadlines::Deadlines;
    /// # use soma_runtime::deadlines::TimerKind;
    /// # use tokio::time::Instant;
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # struct Owner(u32);
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # enum Kind { Blink }
    /// # impl TimerKind for Kind {
    /// #     type Owner = Owner;
    /// #     fn belongs_to(self, _: Owner) -> bool { true }
    /// # }
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _entered = runtime.enter();
    /// # let rank = DeadlineDispatchOrder::new(1).unwrap();
    /// let mut deadlines = Deadlines::default();
    /// let now = Instant::now();
    /// let revision = deadlines.register(Owner(1), Kind::Blink, rank, now);
    /// assert!(deadlines.transfer(Owner(1), Owner(2), Kind::Blink));
    ///
    /// // The running timer keeps its revision under the new owner.
    /// let due = deadlines
    ///     .pop_due(now, deadlines.revision_cutoff())
    ///     .unwrap();
    /// assert_eq!((due.owner, due.revision), (Owner(2), revision));
    /// ```
    pub fn transfer(&mut self, from: K::Owner, to: K::Owner, kind: K) -> bool {
        assert!(kind.belongs_to(to), "{kind:?} is not a deadline of {to:?}");
        let Some(record) = self
            .records
            .iter_mut()
            .find(|record| record.owner == from && record.kind == kind)
        else {
            return false;
        };
        record.owner = to;
        true
    }

    /// Remove all armed records for a retiring owner, returning the number removed.
    /// The caller must also avoid dispatching previously popped values to a destroyed owner.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_runtime::deadlines::DeadlineDispatchOrder;
    /// # use soma_runtime::deadlines::Deadlines;
    /// # use soma_runtime::deadlines::TimerKind;
    /// # use tokio::time::Instant;
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # struct Owner(u32);
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # enum Kind { Blink, Expire }
    /// # impl TimerKind for Kind {
    /// #     type Owner = Owner;
    /// #     fn belongs_to(self, _: Owner) -> bool { true }
    /// # }
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _entered = runtime.enter();
    /// # let rank = DeadlineDispatchOrder::new(1).unwrap();
    /// let mut deadlines = Deadlines::default();
    /// let now = Instant::now();
    /// deadlines.register(Owner(1), Kind::Blink, rank, now);
    /// deadlines.register(Owner(1), Kind::Expire, rank, now);
    /// deadlines.register(Owner(2), Kind::Blink, rank, now);
    ///
    /// assert_eq!(deadlines.remove_owner(Owner(1)), 2);
    /// assert!(deadlines.is_armed(Owner(2), Kind::Blink));
    /// ```
    pub fn remove_owner(&mut self, owner: K::Owner) -> usize {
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

    /// Poll the earliest timer without removing or dispatching any record.
    /// An empty table stays pending even if its retained sleep has already expired.
    ///
    /// # Examples
    ///
    /// A role loop waits on the table, then pops what became due:
    ///
    /// ```
    /// # use soma_runtime::deadlines::DeadlineDispatchOrder;
    /// # use soma_runtime::deadlines::Deadlines;
    /// # use soma_runtime::deadlines::TimerKind;
    /// # use std::time::Duration;
    /// # use tokio::time::Instant;
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # struct Owner(u32);
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # enum Kind { Blink }
    /// # impl TimerKind for Kind {
    /// #     type Owner = Owner;
    /// #     fn belongs_to(self, _: Owner) -> bool { true }
    /// # }
    /// # let rank = DeadlineDispatchOrder::new(1).unwrap();
    /// let runtime = soma_runtime::runtime_startup::build_current_thread()?;
    /// runtime.block_on(async {
    ///     let mut deadlines = Deadlines::default();
    ///     deadlines.register(Owner(1), Kind::Blink, rank, Instant::now() + Duration::from_millis(5));
    ///
    ///     std::future::poll_fn(|cx| deadlines.poll_ready(cx)).await;
    ///     let due = deadlines.pop_due(Instant::now(), deadlines.revision_cutoff());
    ///     assert_eq!(due.map(|due| due.owner), Some(Owner(1)));
    /// });
    /// # Ok::<(), std::io::Error>(())
    /// ```
    pub fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<()> {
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

    /// Snapshot the latest arm revision before a bounded dispatch turn.
    /// Reusing this cutoff for every pop defers callback-driven rearms to a later turn.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_runtime::deadlines::DeadlineDispatchOrder;
    /// # use soma_runtime::deadlines::Deadlines;
    /// # use soma_runtime::deadlines::TimerKind;
    /// # use tokio::time::Instant;
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # struct Owner(u32);
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # enum Kind { Blink }
    /// # impl TimerKind for Kind {
    /// #     type Owner = Owner;
    /// #     fn belongs_to(self, _: Owner) -> bool { true }
    /// # }
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _entered = runtime.enter();
    /// # let rank = DeadlineDispatchOrder::new(1).unwrap();
    /// let mut deadlines = Deadlines::default();
    /// let now = Instant::now();
    /// let cutoff = deadlines.revision_cutoff();
    /// // Armed after the cutoff was taken: already due, but not in this turn.
    /// deadlines.register(Owner(1), Kind::Blink, rank, now);
    /// assert!(
    ///     deadlines
    ///         .pop_due(now, cutoff)
    ///         .is_none()
    /// );
    /// assert!(
    ///     deadlines
    ///         .pop_due(now, deadlines.revision_cutoff())
    ///         .is_some()
    /// );
    /// ```
    pub fn revision_cutoff(&self) -> DeadlineRevision {
        DeadlineRevision(self.last_revision)
    }

    /// Remove the earliest eligible record by due time, then owner-supplied dispatch rank.
    /// Returns `None` if no record is due by `now` with a revision at or below the turn's
    /// cutoff. Removal and sleep reset happen before the caller dispatches the result.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_runtime::deadlines::DeadlineDispatchOrder;
    /// # use soma_runtime::deadlines::Deadlines;
    /// # use soma_runtime::deadlines::TimerKind;
    /// # use std::time::Duration;
    /// # use tokio::time::Instant;
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # struct Owner(u32);
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # enum Kind { Blink }
    /// # impl TimerKind for Kind {
    /// #     type Owner = Owner;
    /// #     fn belongs_to(self, _: Owner) -> bool { true }
    /// # }
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _entered = runtime.enter();
    /// # let rank = DeadlineDispatchOrder::new(1).unwrap();
    /// let mut deadlines = Deadlines::default();
    /// let now = Instant::now();
    /// deadlines.register(Owner(1), Kind::Blink, rank, now + Duration::from_secs(1));
    /// let cutoff = deadlines.revision_cutoff();
    ///
    /// assert!(
    ///     deadlines
    ///         .pop_due(now, cutoff)
    ///         .is_none()
    /// );
    /// assert!(
    ///     deadlines
    ///         .pop_due(now + Duration::from_secs(1), cutoff)
    ///         .is_some()
    /// );
    /// ```
    pub fn pop_due(&mut self, now: Instant, revision_cutoff: DeadlineRevision) -> Option<DueDeadline<K>> {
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

    /// Whether this exact owner/kind pair has a record, even if already due but not dispatched.
    ///
    /// # Examples
    ///
    /// ```
    /// # use soma_runtime::deadlines::DeadlineDispatchOrder;
    /// # use soma_runtime::deadlines::Deadlines;
    /// # use soma_runtime::deadlines::TimerKind;
    /// # use tokio::time::Instant;
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # struct Owner(u32);
    /// # #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    /// # enum Kind { Blink, Expire }
    /// # impl TimerKind for Kind {
    /// #     type Owner = Owner;
    /// #     fn belongs_to(self, _: Owner) -> bool { true }
    /// # }
    /// # let runtime = soma_runtime::runtime_startup::build_current_thread().unwrap();
    /// # let _entered = runtime.enter();
    /// # let rank = DeadlineDispatchOrder::new(1).unwrap();
    /// let mut deadlines = Deadlines::default();
    /// let now = Instant::now();
    /// deadlines.register(Owner(1), Kind::Blink, rank, now);
    /// assert!(deadlines.is_armed(Owner(1), Kind::Blink));
    /// assert!(!deadlines.is_armed(Owner(1), Kind::Expire));
    ///
    /// deadlines.pop_due(now, deadlines.revision_cutoff());
    /// assert!(!deadlines.is_armed(Owner(1), Kind::Blink));
    /// ```
    pub fn is_armed(&self, owner: K::Owner, kind: K) -> bool {
        self.records
            .iter()
            .any(|record| record.owner == owner && record.kind == kind)
    }

    /// Retarget the existing sleep to the earliest record; keep it untouched when empty.
    /// A nonempty table must already have created its sleep during registration.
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

    /// Locate the minimum due-time/rank pair, or `None` for an empty table.
    fn earliest_index(&self) -> Option<usize> {
        self.records
            .iter()
            .enumerate()
            .min_by_key(|(_, record)| (record.deadline, record.dispatch_order))
            .map(|(index, _)| index)
    }

    /// Locate the minimum due-time/rank pair admitted by this turn's time and revision cutoff.
    fn earliest_due_index(&self, now: Instant, revision_cutoff: DeadlineRevision) -> Option<usize> {
        self.records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.deadline <= now && record.revision <= revision_cutoff)
            .min_by_key(|(_, record)| (record.deadline, record.dispatch_order))
            .map(|(index, _)| index)
    }
}

#[cfg(test)]
mod tests {
    use tokio::time;
    fn next_deadline(deadlines: &Deadlines<TestKind>) -> Option<time::Instant> {
        deadlines
            .earliest_index()
            .map(|index| deadlines.records[index].deadline)
    }

    use std::task::{Context, Poll, Waker};
    use std::time::Duration;

    use tokio::runtime::{Builder, Runtime};
    use tokio::time::{Instant, advance};

    use super::*;

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TestOwner {
        Role,
        Client(u32),
    }

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum TestKind {
        KeyRepeat,
        Status,
        Message,
        Tidy,
        Redraw,
        Lock,
    }

    impl TimerKind for TestKind {
        type Owner = TestOwner;

        fn belongs_to(self, owner: TestOwner) -> bool {
            matches!(
                (self, owner),
                (Self::Tidy | Self::Redraw, TestOwner::Role)
                    | (Self::KeyRepeat | Self::Status | Self::Message, TestOwner::Client(_))
            )
        }
    }

    fn paused_runtime() -> Runtime {
        Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .expect("failed to build paused deadline runtime")
    }

    fn order(rank: u64) -> DeadlineDispatchOrder {
        DeadlineDispatchOrder::new(rank).expect("test dispatch rank is nonzero")
    }

    fn poll_ready(deadlines: &mut Deadlines<TestKind>) -> Poll<()> {
        let mut context = Context::from_waker(Waker::noop());
        deadlines.poll_ready(&mut context)
    }

    /// A kind armed for an owner of another type is a programming error, not a recoverable registration result.
    #[test]
    #[should_panic(expected = "is not a deadline of")]
    fn a_kind_of_another_owner_type_panics() {
        let runtime = paused_runtime();
        let _entered = runtime.enter();
        let mut deadlines = Deadlines::<TestKind>::default();
        deadlines.register(TestOwner::Client(1), TestKind::Lock, order(1), Instant::now());
    }

    fn dispatch_due_turn(
        deadlines: &mut Deadlines<TestKind>,
        now: Instant,
        budget: usize,
        mut dispatch: impl FnMut(&mut Deadlines<TestKind>, DueDeadline<TestKind>),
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
    fn the_first_registration_takes_revision_one_and_its_dispatch_order() {
        let runtime = paused_runtime();
        let _entered = runtime.enter();
        let now = Instant::now();
        let owner = TestOwner::Client(1);
        let mut deadlines = Deadlines::<TestKind>::default();
        assert_eq!(next_deadline(&deadlines), None);

        let revision = deadlines.register(owner, TestKind::KeyRepeat, order(1), now);
        assert_eq!(revision.get(), 1);
        assert_eq!(
            deadlines
                .records
                .iter()
                .find(|record| record.owner == owner && record.kind == TestKind::KeyRepeat)
                .expect("successful registration left no record")
                .dispatch_order,
            order(1)
        );
    }

    #[test]
    fn existing_reset_is_allocation_free_and_keeps_dispatch_order_and_sleep() {
        use std::ptr;
        let runtime = paused_runtime();
        let _entered = runtime.enter();
        let now = Instant::now();
        let owner = TestOwner::Client(1);
        let mut deadlines = Deadlines::<TestKind>::default();
        let first = deadlines.register(owner, TestKind::Status, order(7), now + Duration::from_secs(20));
        let first_record = *deadlines
            .records
            .iter()
            .find(|record| record.owner == owner && record.kind == TestKind::Status)
            .expect("initial record disappeared");
        let sleep = deadlines
            .sleep
            .as_deref()
            .map(ptr::from_ref)
            .expect("initial registration created no sleep");

        let reset = deadlines.register(owner, TestKind::Status, order(7), now + Duration::from_secs(5));
        let reset_record = deadlines
            .records
            .iter()
            .find(|record| record.owner == owner && record.kind == TestKind::Status)
            .expect("reset removed the record");
        assert_eq!(reset.get(), first.get() + 1);
        assert_eq!(reset_record.dispatch_order, first_record.dispatch_order);
        assert_eq!(
            deadlines
                .sleep
                .as_deref()
                .map(ptr::from_ref),
            Some(sleep)
        );
        assert_eq!(next_deadline(&deadlines), Some(now + Duration::from_secs(5)));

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
        let owner = TestOwner::Client(1);
        let survivor = TestOwner::Client(2);
        let mut deadlines = Deadlines::<TestKind>::default();
        for (target, kind, dispatch_order, delay) in [
            (owner, TestKind::KeyRepeat, order(1), 1),
            (owner, TestKind::Status, order(2), 2),
            (survivor, TestKind::Message, order(3), 3),
        ] {
            deadlines.register(target, kind, dispatch_order, now + Duration::from_secs(delay));
        }

        assert!(deadlines.cancel(owner, TestKind::KeyRepeat));
        assert_eq!(deadlines.remove_owner(owner), 1);
        assert_eq!(
            deadlines
                .records
                .len(),
            1
        );
        assert!(
            deadlines
                .records
                .iter()
                .find(|record| record.owner == survivor && record.kind == TestKind::Message)
                .is_some()
        );
        assert_eq!(next_deadline(&deadlines), Some(now + Duration::from_secs(3)));
    }

    #[test]
    fn one_sleep_tracks_the_earliest_deadline_after_reset_and_cancel() {
        use std::ptr;
        let runtime = paused_runtime();
        let start = {
            let _entered = runtime.enter();
            Instant::now()
        };
        let later = TestOwner::Client(1);
        let earlier = TestOwner::Client(2);
        let mut deadlines = Deadlines::<TestKind>::default();
        {
            let _entered = runtime.enter();
            deadlines.register(later, TestKind::Message, order(2), start + Duration::from_secs(20));
            deadlines.register(earlier, TestKind::Message, order(1), start + Duration::from_secs(5));
        }
        let sleep = deadlines
            .sleep
            .as_deref()
            .map(ptr::from_ref)
            .unwrap();
        assert_eq!(next_deadline(&deadlines), Some(start + Duration::from_secs(5)));
        assert_eq!(poll_ready(&mut deadlines), Poll::Pending);

        assert!(deadlines.cancel(earlier, TestKind::Message));
        assert_eq!(
            deadlines
                .sleep
                .as_deref()
                .map(ptr::from_ref),
            Some(sleep)
        );
        assert_eq!(next_deadline(&deadlines), Some(start + Duration::from_secs(20)));
        runtime.block_on(advance(Duration::from_secs(5)));
        assert_eq!(poll_ready(&mut deadlines), Poll::Pending);
        runtime.block_on(advance(Duration::from_secs(15)));
        assert_eq!(poll_ready(&mut deadlines), Poll::Ready(()));
    }

    #[test]
    fn empty_table_never_polls_a_retained_expired_sleep() {
        use std::ptr;
        let runtime = paused_runtime();
        let _entered = runtime.enter();
        let owner = TestOwner::Role;
        let mut deadlines = Deadlines::<TestKind>::default();
        deadlines.register(owner, TestKind::Redraw, order(1), Instant::now());
        let sleep = deadlines
            .sleep
            .as_deref()
            .map(ptr::from_ref)
            .unwrap();

        assert!(deadlines.cancel(owner, TestKind::Redraw));
        assert!(
            deadlines
                .records
                .is_empty()
        );
        assert_eq!(next_deadline(&deadlines), None);
        assert_eq!(
            deadlines
                .sleep
                .as_deref()
                .map(ptr::from_ref),
            Some(sleep)
        );
        assert_eq!(poll_ready(&mut deadlines), Poll::Pending);
    }

    #[test]
    fn due_dispatch_is_bounded_and_uses_deadline_then_owner_order() {
        let runtime = paused_runtime();
        let _entered = runtime.enter();
        let now = Instant::now();
        let later_first = TestOwner::Client(1);
        let earlier = TestOwner::Client(2);
        let later_second = TestOwner::Client(3);
        let mut deadlines = Deadlines::<TestKind>::default();
        for (owner, dispatch_order, delay) in
            [(later_first, order(2), 20), (earlier, order(3), 10), (later_second, order(1), 20)]
        {
            deadlines.register(owner, TestKind::Message, dispatch_order, now + Duration::from_secs(delay));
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
        let first = TestOwner::Client(1);
        let second = TestOwner::Client(2);
        let mut deadlines = Deadlines::<TestKind>::default();
        deadlines.register(first, TestKind::Message, order(1), now);
        deadlines.register(second, TestKind::Message, order(2), now);

        assert!(deadlines.cancel(first, TestKind::Message));
        deadlines.register(first, TestKind::Message, order(1), now);

        let mut dispatched = Vec::new();
        assert_eq!(dispatch_due_turn(&mut deadlines, now, 2, |_, due| dispatched.push(due.owner)), 2);
        assert_eq!(dispatched, [first, second]);
    }

    #[test]
    fn dispatch_can_cancel_another_due_owner_before_its_callback() {
        let runtime = paused_runtime();
        let _entered = runtime.enter();
        let now = Instant::now();
        let first = TestOwner::Client(1);
        let cancelled = TestOwner::Client(2);
        let survivor = TestOwner::Client(3);
        let mut deadlines = Deadlines::<TestKind>::default();
        for (owner, dispatch_order) in [(first, order(1)), (cancelled, order(2)), (survivor, order(3))] {
            deadlines.register(owner, TestKind::Message, dispatch_order, now);
        }

        let mut dispatched = Vec::new();
        assert_eq!(
            dispatch_due_turn(&mut deadlines, now, 3, |deadlines, due| {
                dispatched.push(due.owner);
                if due.owner == first {
                    assert!(deadlines.cancel(cancelled, TestKind::Message));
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
        let first = TestOwner::Client(1);
        let second = TestOwner::Client(2);
        let mut deadlines = Deadlines::<TestKind>::default();
        deadlines.register(first, TestKind::Message, order(1), now);
        deadlines.register(second, TestKind::Message, order(2), now);

        let mut first_turn = Vec::new();
        assert_eq!(
            dispatch_due_turn(&mut deadlines, now, 1, |deadlines, due| {
                first_turn.push(due.owner);
                deadlines.register(first, TestKind::Message, order(1), now);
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
        let mut deadlines = Deadlines::<TestKind>::default();
        deadlines.register(TestOwner::Role, TestKind::Tidy, order(1), now);
        deadlines.register(TestOwner::Role, TestKind::Redraw, order(2), now);

        let mut first_turn = Vec::new();
        assert_eq!(
            dispatch_due_turn(&mut deadlines, now, 8, |deadlines, due| {
                first_turn.push(due.kind);
                if due.kind == TestKind::Tidy {
                    deadlines.register(TestOwner::Role, TestKind::Redraw, order(2), now);
                }
            }),
            1
        );
        assert_eq!(first_turn, [TestKind::Tidy]);
        assert_eq!(
            deadlines
                .records
                .len(),
            1
        );

        let mut second_turn = Vec::new();
        assert_eq!(dispatch_due_turn(&mut deadlines, now, 8, |_, due| second_turn.push(due.kind)), 1);
        assert_eq!(second_turn, [TestKind::Redraw]);
        assert!(
            deadlines
                .records
                .is_empty()
        );
    }
}
