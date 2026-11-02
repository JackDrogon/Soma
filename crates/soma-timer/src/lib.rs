//! The role's timer records as plain data (tmux's `evtimer`s, without the event loop).
//!
//! A domain names its timers with a [`TimerKind`] and owns a [`Deadlines`] table of them; every table takes its
//! equal-time ranks from the role's one [`DispatchOrders`]. Tables hold no sleep and read no clock: the role driver
//! sleeps until the earliest [`Deadlines::next_due`] across all tables, then pops due records in one
//! `(due time, rank)` order.
//!
//! [`TimerKind`]: deadlines::TimerKind
//! [`Deadlines`]: deadlines::Deadlines
//! [`DispatchOrders`]: deadlines::DispatchOrders
//! [`Deadlines::next_due`]: deadlines::Deadlines::next_due

/// Timer records keyed by owner and kind, popped in due order with owner-assigned ranks.
pub mod deadlines;
/// One owner family's timer records, operated through shared borrows.
pub mod timer_table;
/// The monotonic instant sampled for the role's current turn, which timers are armed from.
pub mod turn_time;
