//! Lifetime witnesses for the native resource census.
//!
//! Counts follow values, not owner tables: a lease, handoff descriptor, unreaped
//! task or payload remains visible after the table that named it disappears.
//! Ordinary builds retain the empty, zero-sized twins without a diagnostic ledger.

mod descriptor;
mod descriptor_witness;
mod join_debt;
// Crate-visible so `test_support` can hand the counts to other crates' tests; production never exports them.
#[cfg(soma_internal_resource_probe)]
pub(crate) mod ledger;
mod lifetime;
mod payload;

pub use descriptor::Descriptor;
pub(crate) use join_debt::JoinDebt;
#[cfg(soma_internal_resource_probe)]
pub(crate) use ledger::{LiveCounts, live_counts};
pub(crate) use lifetime::{Lifetime, Tracked, watch};
pub use payload::Payload;
