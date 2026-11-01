//! The command queue's state-machine data: shared state, owners, item order, items and their storage.

/// Once-only queue work and the domain identities needed to resume it.
pub mod continuation;
/// Queue item ordering without ownership of the items or their effects.
pub mod item_order;
/// Deferred command arguments, retained clients, and parse provenance.
pub mod prepared_command;
/// Individual queue entries, lifecycle states, and deferred completion pins.
pub mod queue_item;
/// Batches of command or continuation items before queue admission.
pub mod queue_item_batch;
/// Identities distinguishing the global queue from each client's queue.
pub mod queue_owner;
/// Targets, flags, key events, and formats shared by a command list's items.
pub mod queue_state;
/// Ownership and lookup of queued items with execution and group serials.
pub mod queue_store;
/// Named wait channels and event waiters with their pending queue identities.
pub mod wait_for_state;
/// Role-owned storage and borrowing for wait-for state.
pub mod wait_state;

#[cfg(test)]
mod test_fixtures;
