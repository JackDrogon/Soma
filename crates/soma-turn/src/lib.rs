//! The tools one role's turn loop uses: a shared wall-clock sample, a pending-work fence and wake registration,
//! a turn-bounded FIFO, deferred reclamation at safe points, and phase scheduling for the role's tasks.
//! Scopes own cancellation and conditions wait on state without borrowing it across `.await`.
//! Keyed waker sets notify the driver without polling the owners of the recorded keys.
//! This crate uses std, async-task and soma-slots; the single-threaded role driver decides when a turn runs.
//!
//! # Examples
//!
//! Phase order, not spawn order, determines execution:
//!
//! ```
//! use std::cell::RefCell;
//! use std::rc::Rc;
//!
//! use soma_turn::scheduler::{Phase, Scheduler};
//! use soma_turn::scope::Scope;
//!
//! let mut scheduler = Scheduler::new(2);
//! let spawner = scheduler.spawner();
//! let mut scope = Scope::default();
//! // The caller and its thread-local tasks share only the observation log.
//! let order = Rc::new(RefCell::new(Vec::new()));
//! for (phase, name) in [(Phase::new(1), "later"), (Phase::new(0), "first")] {
//!     let task_order = Rc::clone(&order);
//!     spawner.spawn(&mut scope, name, phase, async move {
//!         task_order
//!             .borrow_mut()
//!             .push(name);
//!     });
//! }
//! scheduler.begin_turn();
//! assert_eq!(scheduler.drain(Phase::new(0), 8), 1);
//! assert_eq!(*order.borrow(), ["first"]);
//! assert_eq!(scheduler.drain(Phase::new(1), 8), 1);
//! assert_eq!(*order.borrow(), ["first", "later"]);
//! ```

/// Single-threaded one-shot results shared by finishing code and its sole waiting future.
pub mod completion;
/// Level-triggered waits on state, registered outside the records that own that state.
pub mod condition;
/// Safe-point reclamation queue: values freed only at a turn boundary, never inside a callback.
pub mod deferred_frees;
/// The role's single pending-work fence and waker, shared by every queue that asks for another turn.
pub mod pending_work;
/// Weak guard senders hand release facts to the role at a safe turn boundary.
pub mod release_queue;
/// Thread-local tasks admitted through a shared spawner and drained in their home phases.
pub mod scheduler;
/// Cancellation ownership for groups of scheduled tasks.
pub mod scope;
/// Diagnostic counts of task futures that still exist on the current role thread.
pub mod task_census;
/// Unix seconds sampled once at the start of a server turn.
pub mod turn_clock;
/// A FIFO drained in turn-bounded batches: items pushed during a turn wait for the next one.
pub mod turn_queue;
/// Keyed wake facts that the role driver drains before polling their owners.
pub mod wake_set;

#[cfg(test)]
mod test_fixtures;
